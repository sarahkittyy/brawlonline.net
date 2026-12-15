//! auth.test.ts: its four describes, "Brawlback's sign-in" (auth.ts), "Brawlback's server address and
//! accounts" (server_api.ts), "WebSocket frames" (ws_client.ts) and "the connection check's numbers"
//! (peer_ping.ts).

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ppo_brawlback::auth::*;
use ppo_brawlback::peer_ping::{summarize, Sample, Summary};
use ppo_common::abort::AbortController;
use ppo_common::testing::loopback::again_when_held_up;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

fn client() -> reqwest::Client {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().build().unwrap()
}

fn params(url: &Url) -> Vec<(String, String)> {
    url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect()
}

fn param(url: &Url, name: &str) -> String {
    url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned()).unwrap()
}

#[test]
fn asks_work_os_for_a_fresh_sign_in_with_a_pkce_challenge_as_brawlbacks_client_does() {
    let url = Url::parse(&authorize_url("sign-up", "http://127.0.0.1:8484/auth/callback", "s", "c", None)).unwrap();
    assert_eq!(format!("{}{}", url.origin().ascii_serialization(), url.path()), "https://api.workos.com/user_management/authorize");
    let expected: Vec<(String, String)> = [
        ("response_type", "code"),
        ("client_id", "client_01M5CREEBWWMBRPJMWK3DYD7Z5"),
        ("redirect_uri", "http://127.0.0.1:8484/auth/callback"),
        ("provider", "authkit"),
        ("screen_hint", "sign-up"),
        ("prompt", "login"),
        ("max_age", "0"),
        ("state", "s"),
        ("code_challenge", "c"),
        ("code_challenge_method", "S256"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    assert_eq!(params(&url), expected);
}

#[test]
fn takes_the_code_only_from_its_own_callback() {
    assert_eq!(read_callback("/auth/callback?state=s&code=abc", "s"), Some(Callback::Code("abc".into())));
    assert!(matches!(read_callback("/auth/callback?state=other&code=abc", "s"), Some(Callback::Error(_))));
    assert_eq!(read_callback("/auth/callback?state=s&error=access_denied&error_description=No", "s"), Some(Callback::Error("No".into())));
    assert!(matches!(read_callback("/auth/callback?state=s", "s"), Some(Callback::Error(_))));
    assert_eq!(read_callback("/favicon.ico", "s"), None);
}

/// What the browser does first: asks the listener, which sends it on to the sign-in page.
async fn sign_in_page(opened: &str) -> Url {
    let first = Url::parse(opened).unwrap();
    assert_eq!(first.host_str(), Some("127.0.0.1"));
    assert_eq!(first.path(), "/auth/start");
    let sent_on = client().get(first).send().await.unwrap();
    assert_eq!(sent_on.status().as_u16(), 302);
    Url::parse(sent_on.headers().get("location").unwrap().to_str().unwrap()).unwrap()
}

fn open_url<F, Fut>(f: F) -> OpenUrl
where
    F: Fn(String) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    Arc::new(move |url| {
        let fut = f(url);
        Box::pin(async move {
            fut.await;
            Ok(())
        })
    })
}

fn collect(said: &Arc<Mutex<Vec<String>>>) -> Log {
    let said = said.clone();
    Arc::new(move |message: &str| said.lock().unwrap().push(message.to_string()))
}

#[tokio::test]
async fn sends_the_browser_to_the_listener_first_waits_for_it_to_come_back_and_hands_out_the_code() {
    again_when_held_up("sends_the_browser_to_the_listener_first_waits_for_it_to_come_back_and_hands_out_the_code", || async {
        let asked: Arc<Mutex<Option<Url>>> = Arc::default();
        let said: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut opts = SignInOptions::new(
            "sign-in",
            open_url({
                let asked = asked.clone();
                move |url: String| {
                    let asked = asked.clone();
                    async move {
                        let page = sign_in_page(&url).await;
                        *asked.lock().unwrap() = Some(page.clone());
                        assert_eq!(format!("{}{}", page.origin().ascii_serialization(), page.path()), "https://api.workos.com/user_management/authorize");
                        let mut redirect = Url::parse(&param(&page, "redirect_uri")).unwrap();
                        assert_eq!(redirect.host_str(), Some("127.0.0.1"));
                        assert_eq!(redirect.port(), Url::parse(&url).unwrap().port());
                        // A stray request first, and a start that is not this sign-in's: neither is the answer.
                        assert_eq!(client().get(redirect.join("/favicon.ico").unwrap()).send().await.unwrap().status().as_u16(), 404);
                        assert_eq!(client().get(redirect.join("/auth/start?n=other").unwrap()).send().await.unwrap().status().as_u16(), 404);
                        redirect.query_pairs_mut().append_pair("state", &param(&page, "state")).append_pair("code", "the-code");
                        let text = client().get(redirect).send().await.unwrap().text().await.unwrap();
                        assert!(text.to_lowercase().contains("complete"));
                    }
                }
            }),
        );
        opts.log = Some(collect(&said));
        let result = sign_in_with_browser(opts).await.unwrap();
        assert_eq!(result.code, "the-code");
        let asked = asked.lock().unwrap().clone().unwrap();
        let challenge = param(&asked, "code_challenge");
        assert_eq!(URL_SAFE_NO_PAD.encode(Sha256::digest(result.code_verifier.as_bytes())), challenge);
        // Every step is in the log, without the code or the state.
        let said = said.lock().unwrap().clone();
        assert!(said.iter().any(|line| line.contains("the browser reached the listener")));
        assert!(said.iter().any(|line| line.contains("came back with a code")));
        assert!(!said.join("\n").contains("the-code"));
        assert!(!said.join("\n").contains(&param(&asked, "state")));
    })
    .await;
}

#[tokio::test]
async fn fails_on_the_sign_in_pages_error_on_cancel_and_when_nobody_comes_back() {
    again_when_held_up("fails_on_the_sign_in_pages_error_on_cancel_and_when_nobody_comes_back", || async {
        let error = sign_in_with_browser(SignInOptions::new(
            "sign-in",
            open_url(|url: String| async move {
                let asked = sign_in_page(&url).await;
                let mut redirect = Url::parse(&param(&asked, "redirect_uri")).unwrap();
                redirect.query_pairs_mut().append_pair("state", &param(&asked, "state")).append_pair("error", "access_denied");
                client().get(redirect).send().await.unwrap();
            }),
        ))
        .await
        .unwrap_err();
        assert!(error.message().contains("access_denied"));
        let abort = AbortController::new();
        let said: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut opts = SignInOptions::new("sign-in", open_url(|_| async {}));
        opts.signal = Some(abort.signal());
        opts.log = Some(collect(&said));
        let waiting = tokio::spawn(sign_in_with_browser(opts));
        tokio::time::sleep(Duration::from_millis(60)).await;
        abort.abort();
        assert_eq!(waiting.await.unwrap(), Err(SignInError::Cancelled));
        let last = said.lock().unwrap().last().cloned().unwrap();
        let re = last.strip_prefix("Brawlback's sign-in: cancelled after ").unwrap();
        let (seconds, rest) = re.split_once(" s, ").unwrap();
        assert!(seconds.chars().all(|c| c.is_ascii_digit()));
        assert!(rest.starts_with("the browser had not come back (0 request"));
        let mut opts = SignInOptions::new("sign-in", open_url(|_| async {}));
        opts.timeout_ms = Some(60);
        assert!(sign_in_with_browser(opts).await.unwrap_err().message().contains("timed out"));
    })
    .await;
}

#[tokio::test]
async fn keeps_one_listener_for_the_launchers_life_tried_until_it_can_be_reached_used_by_each_sign_in() {
    again_when_held_up("keeps_one_listener_for_the_launchers_life_tried_until_it_can_be_reached_used_by_each_sign_in", || async {
        let listener = SignInListener::new(None);
        assert!(listener.ready(5000, None).await.unwrap());
        let port = Url::parse(&listener.redirect_uri()).unwrap().port();
        let sign_in = |code: &'static str| {
            let mut opts = SignInOptions::new(
                "sign-in",
                open_url(move |url: String| async move {
                    assert_eq!(Url::parse(&url).unwrap().port(), port);
                    let asked = sign_in_page(&url).await;
                    let mut redirect = Url::parse(&param(&asked, "redirect_uri")).unwrap();
                    redirect.query_pairs_mut().append_pair("state", &param(&asked, "state")).append_pair("code", code);
                    client().get(redirect).send().await.unwrap();
                }),
            );
            opts.listener = Some(listener.clone());
            sign_in_with_browser(opts)
        };
        assert_eq!(sign_in("one").await.unwrap().code, "one");
        // Between sign-ins nobody waits: an old tab's answer gets nothing.
        let old = format!("http://127.0.0.1:{}/auth/callback?state=x&code=y", port.unwrap());
        assert_eq!(client().get(old).send().await.unwrap().status().as_u16(), 404);
        assert_eq!(sign_in("two").await.unwrap().code, "two");
        listener.close();
    })
    .await;
}

#[tokio::test]
async fn opens_the_browser_only_once_the_listener_can_be_reached_and_a_cancel_ends_the_wait() {
    // A listener nothing gets through to: its own tries are answered by nobody.
    let listener = SignInListener::new(None);
    listener.open().await.unwrap();
    listener.replace_try_once(Arc::new(|_| Box::pin(std::future::pending())));
    let opened = Arc::new(Mutex::new(0));
    let count = |opened: &Arc<Mutex<i32>>| {
        let opened = opened.clone();
        open_url(move |_| {
            *opened.lock().unwrap() += 1;
            async {}
        })
    };
    let abort = AbortController::new();
    let mut opts = SignInOptions::new("sign-in", count(&opened));
    opts.listener = Some(listener.clone());
    opts.signal = Some(abort.signal());
    let waiting = tokio::spawn(sign_in_with_browser(opts));
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(*opened.lock().unwrap(), 0);
    abort.abort();
    assert_eq!(waiting.await.unwrap(), Err(SignInError::Cancelled));
    assert_eq!(*opened.lock().unwrap(), 0);
    // Past its patience the browser is opened all the same.
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let mut opts = SignInOptions::new("sign-in", count(&opened));
    opts.listener = Some(listener.clone());
    opts.warm_up_ms = Some(50);
    opts.timeout_ms = Some(200);
    opts.log = Some(collect(&said));
    assert!(sign_in_with_browser(opts).await.unwrap_err().message().contains("timed out"));
    assert_eq!(*opened.lock().unwrap(), 1);
    assert!(said.lock().unwrap().iter().any(|line| line.contains("could not be reached from this computer")));
    listener.close();
}

#[test]
fn are_the_median_the_mean_step_between_pings_and_the_share_lost_as_brawlbacks_client_counts_them() {
    let samples = vec![(
        "peer".to_string(),
        vec![Sample { nonce: 1.0, micros: 30_400.0 }, Sample { nonce: 2.0, micros: 34_600.0 }, Sample { nonce: 4.0, micros: 31_000.0 }],
    )];
    // Median of 30.4, 31.0, 34.6 ms; steps 4.2 and 3.6 ms; 7 of 10 lost.
    assert_eq!(summarize(&samples, 10.0), Summary { ping_ms: 31.0, jitter_ms: 4.0, loss_percent: 70.0 });
}

use ppo_brawlback::server_api::{account_from, http_base};
use ppo_brawlback::types::BrawlbackAccount;
use ppo_brawlback::ws_client::{decode_frames, encode_frame, MAX_MESSAGE_BYTES};
use ppo_settings::js_json;

#[test]
fn is_reached_over_tls_plain_only_on_this_computer() {
    assert_eq!(http_base("wss://15.204.91.26").unwrap(), "https://15.204.91.26");
    assert_eq!(http_base("wss://15.204.91.26/path?x=1").unwrap(), "https://15.204.91.26");
    assert_eq!(http_base("ws://127.0.0.1:18590").unwrap(), "http://127.0.0.1:18590");
    assert!(http_base("ws://example.com").is_err());
}

#[test]
fn reads_an_account_as_the_server_sends_it() {
    let json = |text: &str| js_json::parse(text).unwrap();
    assert_eq!(
        account_from(&json(r#"{"id":"u1","username":"sara","display_name":"Sara","avatar_url":"https://gravatar.com/a.png"}"#)).unwrap(),
        BrawlbackAccount { id: "u1".into(), username: "sara".into(), display_name: "Sara".into(), avatar_url: Some("https://gravatar.com/a.png".into()) }
    );
    assert_eq!(
        account_from(&json(r#"{"id":"u1","username":"sara","avatar_url":"https://example.com/track.png"}"#)).unwrap(),
        BrawlbackAccount { id: "u1".into(), username: "sara".into(), display_name: "sara".into(), avatar_url: None }
    );
    assert!(account_from(&json(r#"{"username":"sara"}"#)).is_err());
}

#[test]
fn come_back_as_they_were_sent_masked_or_not_short_or_long_also_in_pieces() {
    for length in [0usize, 5, 125, 126, 70_000] {
        let payload = vec![0x61u8; length];
        for mask in [true, false] {
            let frame = encode_frame(0x1, &payload, mask);
            let mut doubled = frame.clone();
            doubled.push(frame[0]);
            let (frames, rest) = decode_frames(&doubled, MAX_MESSAGE_BYTES).unwrap();
            assert_eq!(frames.len(), 1);
            assert!(frames[0].fin);
            assert_eq!(frames[0].opcode, 1);
            assert_eq!(frames[0].payload, payload);
            assert_eq!(rest, 1);
            assert_eq!(decode_frames(&frame[..frame.len() - 1], MAX_MESSAGE_BYTES).unwrap().0.len(), 0);
        }
    }
}

#[test]
fn refuses_a_frame_that_claims_to_be_huge() {
    let mut header = vec![0u8; 10];
    header[0] = 0x81;
    header[1] = 127;
    header[2..10].copy_from_slice(&(1u64 << 40).to_be_bytes());
    assert!(decode_frames(&header, MAX_MESSAGE_BYTES).is_err());
}
