//! The accounts manager: the accounts API's calls with the player's stored session.
//!
//! An answer the page gets is a [`Js`] value: what the server sent, `undefined` where the
//! method answers nothing, `null` where it answers `null`, a boolean for `hasSession`.

use crate::client::{AccountsHttpClient, AccountsHttpError, Thrown};
use crate::session_store::SessionStore;
use crate::types::{
    AccountsErrorBody, AccountsResult, BrowseRulesetsQuery, BugReportSent, ChangelogPageQuery, Js, LeaderboardQuery,
    MatchHistoryQuery,
};
use futures::stream::{FuturesUnordered, StreamExt};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

/// How long the answers asked for at start (prefetchAtStart) wait for the page's first call.
pub const START_ANSWER_MS: f64 = 30_000.0;

type Answer = AccountsResult<Js>;

struct StartAnswers {
    uid: String,
    at: f64,
    me: Option<Early>,
    public_user: Option<Early>,
}

/// An answer asked for at start, once it has come.
type Early = tokio::sync::oneshot::Receiver<Answer>;

/// `tokio::spawn`, with the future run here first as far as it goes without waiting for anything
/// outside it: as a JavaScript `async` function runs when it is called, and the turns it gives way
/// for (an `await` of what is already there) are taken before the event loop looks for I/O again.
/// The future is polled again here as long as it asks to be (at most 64 times); the runtime then
/// polls the task with its own waker.
fn spawn_started(future: impl Future<Output = ()> + Send + 'static) {
    struct Flag(std::sync::atomic::AtomicBool);
    impl futures::task::ArcWake for Flag {
        fn wake_by_ref(flag: &Arc<Self>) {
            flag.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let mut future = Box::pin(future);
    let flag = Arc::new(Flag(std::sync::atomic::AtomicBool::new(false)));
    let waker = futures::task::waker(flag.clone());
    for _ in 0..64 {
        flag.0.store(false, std::sync::atomic::Ordering::SeqCst);
        if future.as_mut().poll(&mut std::task::Context::from_waker(&waker)).is_ready() {
            return;
        }
        if !flag.0.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
    }
    tokio::spawn(future);
}

#[derive(Clone, Copy)]
enum StartKind {
    Me,
    PublicUser,
}

struct Inner {
    client: AccountsHttpClient,
    sessions: Arc<SessionStore>,
    now: Box<dyn Fn() -> f64 + Send + Sync>,
    start: Mutex<Option<StartAnswers>>,
}

/// Main-process side of the accounts integration: owns the session tokens and turns every call
/// into an `AccountsResult` for the renderer. A handle: clones are the same manager.
#[derive(Clone)]
pub struct AccountsManager(Arc<Inner>);

impl AccountsManager {
    pub fn new(client: AccountsHttpClient, sessions: Arc<SessionStore>) -> Self {
        Self::with_clock(client, sessions, ppo_common::js::date_now)
    }

    /// `now`: `Date.now()`.
    pub fn with_clock(client: AccountsHttpClient, sessions: Arc<SessionStore>, now: impl Fn() -> f64 + Send + Sync + 'static) -> Self {
        Self(Arc::new(Inner { client, sessions, now: Box::new(now), start: Mutex::new(None) }))
    }

    /// Asks the server for what the page's start waits for before it shows anything (the active
    /// account's record, then its ranked profile), as soon as the app is ready: the page asks about
    /// half a second later on a fast PC, once its own start is done, and then waited for both, one
    /// after the other, the first over a new connection. Each answer goes to the page's first call
    /// for it within START_ANSWER_MS, if the server gave it (after a network error the call asks
    /// again).
    ///
    /// The two requests run as one task of the tokio runtime this is called in: `me` is started first
    /// and waits at once for the session (a turn even when the file has been read:
    /// [`SessionStore::get`]), so `publicUser`'s request is started meanwhile and is the first on its
    /// way; after that each is taken up again in the order of what it waited for, not by which of two
    /// tasks a worker thread runs first. So the server gets the public user's request first
    /// (tests/prefetch_order.rs). What is done before the first wait is done here, when this is
    /// called.
    pub fn prefetch_at_start(&self, uid: &str) {
        let at = (self.0.now)();
        let (me_answer, me) = tokio::sync::oneshot::channel();
        let (public_user_answer, public_user) = tokio::sync::oneshot::channel();
        let mut started: FuturesUnordered<Pin<Box<dyn Future<Output = ()> + Send>>> = FuturesUnordered::new();
        let (this, id) = (self.clone(), uid.to_owned());
        started.push(Box::pin(async move {
            let _ = me_answer.send(this.fetch_me(&id).await);
        }));
        let (this, id) = (self.clone(), uid.to_owned());
        started.push(Box::pin(async move {
            let _ = public_user_answer.send(this.fetch_public_user(&id).await);
        }));
        spawn_started(async move { while started.next().await.is_some() {} });
        *self.0.start.lock().unwrap() = Some(StartAnswers { uid: uid.to_owned(), at, me: Some(me), public_user: Some(public_user) });
    }

    /// The start's answer of `kind` for `uid`, once, if it is still fresh.
    fn take_start(&self, uid: &str, kind: StartKind) -> Option<Early> {
        let mut start = self.0.start.lock().unwrap();
        let start = start.as_mut()?;
        if start.uid != uid || (self.0.now)() - start.at > START_ANSWER_MS {
            return None;
        }
        match kind {
            StartKind::Me => start.me.take(),
            StartKind::PublicUser => start.public_user.take(),
        }
    }

    fn forget_start(&self) {
        *self.0.start.lock().unwrap() = None;
    }

    /// (What the call does before its first `await` is done when it is called: here and in
    /// `login`, `logout`, `me` and `public_user`.)
    pub fn sign_up(&self, req: &Js) -> impl Future<Output = Answer> + Send + 'static {
        self.forget_start();
        let (this, req) = (self.clone(), req.clone());
        async move {
            wrap(async {
                let answer = this.0.client.sign_up(&req).await?;
                this.keep_login(&answer).await
            })
            .await
        }
    }

    pub fn login(&self, email: &Js, password: &Js) -> impl Future<Output = Answer> + Send + 'static {
        self.forget_start();
        let (this, email, password) = (self.clone(), email.clone(), password.clone());
        async move {
            wrap(async {
                let answer = this.0.client.login(&email, &password).await?;
                this.keep_login(&answer).await
            })
            .await
        }
    }

    /// `const { sessionToken, user } = answer; await this.sessions.set(user.uid, sessionToken); return user`.
    async fn keep_login(&self, answer: &Js) -> Result<Js, Thrown> {
        answer.destructure("sessionToken")?;
        let session_token = answer.get("sessionToken")?;
        let user = answer.get("user")?;
        let uid = user.get("uid")?;
        self.0.sessions.set_js(&uid.to_js_string(), &session_token).await?;
        Ok(user)
    }

    pub fn logout(&self, uid: &str) -> impl Future<Output = Answer> + Send + 'static {
        self.forget_start();
        let (this, uid) = (self.clone(), uid.to_owned());
        async move {
            wrap(async {
                let token = this.0.sessions.get(&uid).await;
                this.0.sessions.delete(&uid).await?;
                if let Some(token) = token.filter(|token| !token.is_empty()) {
                    // Best effort: the local session is already gone even if the server is unreachable.
                    let _ = this.0.client.logout(&token).await;
                }
                Ok(Js::null())
            })
            .await
        }
    }

    pub async fn has_session(&self, uid: &str) -> Answer {
        Ok(Js::of(self.0.sessions.get(uid).await.is_some_and(|token| !token.is_empty())))
    }

    pub fn me(&self, uid: &str) -> impl Future<Output = Answer> + Send + 'static {
        let early = self.take_start(uid, StartKind::Me);
        let (this, uid) = (self.clone(), uid.to_owned());
        async move {
            match settled(early).await {
                Some(answer) => answer,
                None => this.fetch_me(&uid).await,
            }
        }
    }

    async fn fetch_me(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.me(&token).await }).await
    }

    pub async fn resend_verification(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { null(self.0.client.resend_verification(&token).await) }).await
    }

    pub async fn change_email(&self, uid: &str, email: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.change_email(&token, email).await }).await
    }

    pub async fn request_password_reset(&self, email: &Js) -> Answer {
        wrap(async { null(self.0.client.request_password_reset(email).await) }).await
    }

    pub async fn init_netplay(&self, uid: &str, code_start: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.init_netplay(&token, code_start).await }).await
    }

    pub async fn rename(&self, uid: &str, display_name: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.rename(&token, display_name).await }).await
    }

    /// `game`: a mod's Ranked (start-up's early answer is P+'s, so only taken without one).
    pub fn public_user(&self, uid: &str, game: &Js) -> impl Future<Output = Answer> + Send + 'static {
        let early = if game.truthy() { None } else { self.take_start(uid, StartKind::PublicUser) };
        let (this, uid, game) = (self.clone(), uid.to_owned(), game.clone());
        async move {
            if game.truthy() {
                return wrap(this.0.client.public_user(&uid, &game)).await;
            }
            match settled(early).await {
                Some(answer) => answer,
                None => this.fetch_public_user(&uid).await,
            }
        }
    }

    async fn fetch_public_user(&self, uid: &str) -> Answer {
        wrap(self.0.client.public_user(uid, &Js::UNDEFINED)).await
    }

    pub async fn update_profile(&self, uid: &str, update: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.update_profile(&token, update).await }).await
    }

    pub async fn profile(&self, id: &Js, game: &Js) -> Answer {
        wrap(self.0.client.profile(&id.to_js_string(), game)).await
    }

    pub async fn cooldown_notice(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.cooldown_notice(&token).await }).await
    }

    pub async fn dismiss_cooldown_notice(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { undefined(self.0.client.dismiss_cooldown_notice(&token).await) }).await
    }

    pub async fn twitch_link(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.twitch_link(&token).await }).await
    }

    pub async fn twitch_connect(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.twitch_connect(&token).await }).await
    }

    pub async fn twitch_disconnect(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { undefined(self.0.client.twitch_disconnect(&token).await) }).await
    }

    pub async fn discord_link(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.discord_link(&token).await }).await
    }

    pub async fn discord_connect(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.discord_connect(&token).await }).await
    }

    pub async fn discord_disconnect(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { undefined(self.0.client.discord_disconnect(&token).await) }).await
    }

    pub async fn twitch_streams(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.twitch_streams(&token).await }).await
    }

    pub async fn launcher_settings(&self) -> Answer {
        wrap(self.0.client.launcher_settings()).await
    }

    pub async fn leaderboard(&self, query: &LeaderboardQuery) -> Answer {
        wrap(self.0.client.leaderboard(query)).await
    }

    pub async fn match_history(&self, uid: &str, query: &MatchHistoryQuery) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.match_history(&token, query).await }).await
    }

    pub async fn opponents(&self, uid: &str, q: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.opponents(&token, q).await }).await
    }

    pub async fn friends_leaderboard(&self, uid: &str, game: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.friends_leaderboard(&token, game).await }).await
    }

    /// The placed players per rank of `game`'s Ranked (public), for the leaderboard's rank chart.
    pub async fn rank_counts(&self, game: &Js) -> Answer {
        wrap(self.0.client.rank_counts(game)).await
    }

    pub async fn rooms(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.rooms(&token).await }).await
    }

    pub async fn start_search(&self, uid: &str, mode: &Js, games: &Js) -> Answer {
        self.with_session(uid, |token| async move { undefined(self.0.client.start_search(&token, mode, games).await) }).await
    }

    pub async fn cancel_search(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { undefined(self.0.client.cancel_search(&token).await) }).await
    }

    /// A `LauncherSearchStatus` ([`crate::types::LauncherSearchStatus`]) as the page gets it.
    pub async fn search_status(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move {
            let status = self.0.client.search_status(&token).await?;
            Ok(Js::of(serde_json::to_value(status).expect("a search status is JSON")))
        })
        .await
    }

    pub async fn set_room_name(&self, uid: &str, kind: &Js, name: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.set_room_name(&token, kind, name).await }).await
    }

    pub async fn admin_players(&self, uid: &str, q: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.admin_players(&token, q).await }).await
    }

    pub async fn admin_user(&self, uid: &str, target: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.admin_user(&token, &target.to_js_string()).await }).await
    }

    pub async fn admin_set_muted(&self, uid: &str, target: &Js, muted: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.admin_set_muted(&token, &target.to_js_string(), muted).await })
            .await
    }

    pub async fn admin_set_banned(&self, uid: &str, target: &Js, banned: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.admin_set_banned(&token, &target.to_js_string(), banned).await })
            .await
    }

    pub async fn admin_update_user(&self, uid: &str, target: &Js, update: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.admin_update_user(&token, &target.to_js_string(), update).await })
            .await
    }

    pub async fn admin_code_owner(&self, uid: &str, code: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.admin_code_owner(&token, code).await }).await
    }

    pub async fn admin_rename_room(&self, uid: &str, code: &Js, name: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.admin_rename_room(&token, &code.to_js_string(), name).await })
            .await
    }

    /// A tournaments call (client.rs `tournament`); `uid` null or undefined: without a session, what
    /// anyone may read.
    pub async fn tournament(&self, uid: &Js, method: &Js, path: &Js, body: &Js) -> Answer {
        let (method, path) = (method.to_js_string(), path.to_js_string());
        if uid.is_nullish() {
            return wrap(self.0.client.tournament(None, &method, &path, body)).await;
        }
        let uid = uid.to_js_string();
        self.with_session(&uid, |token| async move { self.0.client.tournament(Some(&token), &method, &path, body).await }).await
    }

    pub async fn admin_mods(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.admin_mods(&token).await }).await
    }

    pub async fn admin_save_mod(&self, uid: &str, id: &Js, edit: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.admin_save_mod(&token, id, edit).await }).await
    }

    pub async fn admin_delete_mod(&self, uid: &str, id: &Js) -> Answer {
        self.with_session(uid, |token| async move { undefined(self.0.client.admin_delete_mod(&token, id).await) }).await
    }

    /// Puts the file `path` of this machine on the server (client.rs `admin_upload_mod_file`).
    pub async fn admin_upload_mod_file(&self, uid: &str, path: &str) -> Answer {
        self.with_session(uid, |token| async move {
            let file = tokio::fs::read(path).await.map_err(|e| Thrown::Other(format!("Could not read the file: {e}")))?;
            self.0.client.admin_upload_mod_file(&token, file).await
        })
        .await
    }

    pub async fn mod_room(&self, uid: &str, code: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.mod_room(&token, code).await }).await
    }

    /// An Other Games room's SD card listing, put on the server by its host (ppo-dolphin-mods' sd_listing).
    pub async fn upload_sd_listing(&self, uid: &str, root: &str, listing: Vec<u8>) -> Answer {
        self.with_session(uid, |token| async move { undefined(self.0.client.upload_sd_listing(&token, root, listing).await) }).await
    }

    /// A room card's listing; an error with status 404 when the server has none.
    pub async fn sd_listing(&self, uid: &str, root: &str) -> AccountsResult<Vec<u8>> {
        self.with_session(uid, |token| async move { self.0.client.sd_listing(&token, root).await }).await
    }

    /// A lobby's save, put on the server by its host (ppo-dolphin-mods' room_save).
    pub async fn upload_room_save(&self, uid: &str, key: &str, pack: Vec<u8>) -> Answer {
        self.with_session(uid, |token| async move { undefined(self.0.client.upload_room_save(&token, key, pack).await) }).await
    }

    /// A lobby's save; an error with status 404 when the server has none.
    pub async fn room_save(&self, uid: &str, key: &str) -> AccountsResult<Vec<u8>> {
        self.with_session(uid, |token| async move { self.0.client.room_save(&token, key).await }).await
    }

    pub async fn ruleset(&self, code: &Js) -> Answer {
        wrap(self.0.client.ruleset(&code.to_js_string())).await
    }

    pub async fn latest_changelog(&self) -> Answer {
        wrap(self.0.client.latest_changelog()).await
    }

    pub async fn changelogs(&self, query: &ChangelogPageQuery) -> Answer {
        wrap(self.0.client.changelogs(query)).await
    }

    pub async fn browse_rulesets(&self, query: &BrowseRulesetsQuery) -> Answer {
        wrap(self.0.client.browse_rulesets(query)).await
    }

    pub async fn my_rulesets(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.my_rulesets(&token).await }).await
    }

    pub async fn recent_rulesets(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.recent_rulesets(&token).await }).await
    }

    pub async fn publish_ruleset(&self, uid: &str, req: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.publish_ruleset(&token, req).await }).await
    }

    pub async fn set_ruleset_hidden(&self, uid: &str, code: &Js, hidden: &Js) -> Answer {
        self.with_session(uid, |token| async move {
            null(self.0.client.set_ruleset_hidden(&token, &code.to_js_string(), hidden).await)
        })
        .await
    }

    pub async fn create_ruleset_draft(&self, uid: &str, req: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.create_ruleset_draft(&token, req).await }).await
    }

    pub async fn update_ruleset_draft(&self, uid: &str, id: &Js, req: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.update_ruleset_draft(&token, &id.to_js_string(), req).await })
            .await
    }

    pub async fn delete_ruleset_draft(&self, uid: &str, id: &Js) -> Answer {
        self.with_session(uid, |token| async move { null(self.0.client.delete_ruleset_draft(&token, &id.to_js_string()).await) })
            .await
    }

    pub async fn remembered_ruleset(&self, uid: &str) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.remembered_ruleset(&token).await }).await
    }

    pub async fn set_remembered_ruleset(&self, uid: &str, code: &Js) -> Answer {
        self.with_session(uid, |token| async move { self.0.client.set_remembered_ruleset(&token, code).await }).await
    }

    /// A bug report: its text first (with `uid`'s session when there is one; logged out it goes
    /// without an account, since logging in may be what is broken), then the logs zip `logs` makes.
    /// The text is kept when the zip fails, and the answer says why it did.
    ///
    /// `uid`: the account, or `null`. `logs`' error is the thrown error's message.
    pub async fn send_bug_report<Logs, Zip>(&self, uid: &Js, req: &Js, logs: Logs) -> AccountsResult<BugReportSent>
    where
        Logs: FnOnce() -> Zip + Send,
        Zip: Future<Output = Result<Vec<u8>, String>> + Send,
    {
        wrap(async {
            let token = if uid.truthy() { self.0.sessions.get(&uid.to_js_string()).await } else { None };
            let created = self.0.client.create_bug_report(token.as_deref(), req).await?;
            // const { id, uploadToken } = created
            created.destructure("id")?;
            let id = created.get("id")?;
            let upload_token = created.get("uploadToken")?;
            let sent: Result<(), Thrown> = async {
                let zip = logs().await.map_err(Thrown::Other)?;
                self.0.client.upload_bug_report_logs(&id, &upload_token, zip).await
            }
            .await;
            Ok(match sent {
                Ok(()) => BugReportSent { id, logs_sent: true, logs_error: None },
                Err(err) => BugReportSent { id, logs_sent: false, logs_error: Some(err.message().to_owned()) },
            })
        })
        .await
    }

    /// The account's session token (for the social stream, which is not a JSON call).
    pub async fn session_token(&self, uid: &str) -> Option<String> {
        self.0.sessions.get(uid).await
    }

    async fn with_session<'a, T, F, Fut>(&'a self, uid: &'a str, f: F) -> AccountsResult<T>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<T, Thrown>> + 'a,
    {
        wrap(async {
            let Some(token) = self.0.sessions.get(uid).await.filter(|token| !token.is_empty()) else {
                return Err(AccountsHttpError::new("no_session", "Your session has expired. Please log in again.", Some(401), None).into());
            };
            match f(token).await {
                Ok(value) => Ok(value),
                Err(err) => {
                    if err.status() == Some(401) {
                        // Expired or revoked (password change, ban): forget it so the UI asks for a login.
                        self.0.sessions.delete(uid).await?;
                    }
                    Err(err)
                }
            }
        })
        .await
    }
}

/// The start's answer when it is one to give the page: `early && serverAnswered(early)`.
async fn settled(early: Option<Early>) -> Option<Answer> {
    let answer = early?.await.ok()?;
    server_answered(&answer).then_some(answer)
}

/// A settled answer: a value, or an error that asking again would not change (no stored session, an
/// expired one, a 4xx). Not a request that never reached the server or a 5xx, which may pass.
fn server_answered(result: &Answer) -> bool {
    match result {
        Ok(_) => true,
        Err(error) if error.code == "no_session" => true,
        Err(error) => error.http_status().is_some_and(|status| (400..500).contains(&status)),
    }
}

async fn wrap<T>(f: impl Future<Output = Result<T, Thrown>>) -> AccountsResult<T> {
    match f.await {
        Ok(value) => Ok(value),
        Err(Thrown::Http(err)) => Err(err.to_body()),
        Err(Thrown::Other(message)) => Err(AccountsErrorBody::internal(message)),
    }
}

/// A method that is `void`.
fn undefined(done: Result<(), Thrown>) -> Result<Js, Thrown> {
    done.map(|()| Js::UNDEFINED)
}

/// A method that answers `null`.
fn null(done: Result<(), Thrown>) -> Result<Js, Thrown> {
    done.map(|()| Js::null())
}
