//! The pictures a skin came without, made of its costume file (docs/design/skins-library.md §5.1): costume_render
//! draws them, no game needed, in the order they are asked for and two skins at a time.

use crate::extra_slots::Image;
use crate::fighters::by_kind;
use crate::library::Library;
use costume_render::Rgba;
use ppo_core::Scope;
use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOG: Scope = Scope::new("skins/art");

/// Skins drawn at once: each takes a core for about 0.2 s, and some 50 MB.
const AT_ONCE: usize = 2;
/// How often to look whether the open game was closed.
const PLAYING_POLL: Duration = Duration::from_millis(500);

/// A skin's portrait, stock icon and battle portrait, in the order of art.rs' KINDS.
pub type Art = [Image; 3];

pub struct ArtDeps {
    /// Draws a skin (its sha256): [`draw`]. Called where it may take its time.
    pub draw: Arc<dyn Fn(&str) -> Result<Art, String> + Send + Sync>,
    /// A game is open: what the launcher draws by itself waits.
    pub playing: Arc<dyn Fn() -> bool + Send + Sync>,
    /// A skin drawn, or that could not be (`None`).
    pub on_drawn: Arc<dyn Fn(String, Option<Art>) + Send + Sync>,
}

struct Asked {
    sha256: String,
    /// The player didn't ask for it now.
    by_itself: bool,
}

#[derive(Default)]
struct Work {
    queue: VecDeque<Asked>,
    drawing: BTreeSet<String>,
    workers: usize,
}

pub struct ArtService {
    deps: ArtDeps,
    work: Mutex<Work>,
}

/// The pictures of the library's skin `sha256`.
pub fn draw(user_data: &Path, sha256: &str) -> Result<Art, String> {
    let library = Library::open(user_data);
    let skin = library.get(sha256).ok_or("No such skin")?;
    let fighter = by_kind(skin.kind).ok_or("not a fighter of Project+'s")?;
    let pac = std::fs::read(library.pac_path(sha256)).map_err(|e| e.to_string())?;
    let made = costume_render::render(&pac, fighter.name)?;
    let image = |r: Rgba| Image { width: r.width, height: r.height, rgba: r.rgba };
    Ok([image(made.csp), image(made.stc), image(made.bp)])
}

impl ArtService {
    pub fn new(deps: ArtDeps) -> Arc<ArtService> {
        Arc::new(ArtService { deps, work: Mutex::default() })
    }

    /// Draws these skins, each coming through `on_drawn`; one being drawn now isn't drawn twice. `by_itself`: the
    /// player didn't ask for them now, so they wait while a game is open.
    pub fn make(self: &Arc<Self>, shas: &[String], by_itself: bool) {
        let mut work = self.work.lock().unwrap();
        for sha256 in shas {
            if let Some(asked) = work.queue.iter_mut().find(|a| a.sha256 == *sha256) {
                asked.by_itself &= by_itself;
            } else if !work.drawing.contains(sha256) {
                work.queue.push_back(Asked { sha256: sha256.clone(), by_itself });
            }
        }
        while work.workers < AT_ONCE.min(work.queue.len() + work.drawing.len()) {
            work.workers += 1;
            let me = self.clone();
            tokio::spawn(async move { me.run().await });
        }
    }

    /// The player cancelled these: the ones not begun are not drawn, and `on_drawn` isn't told of them.
    pub fn cancel(&self, shas: &[String]) {
        self.work.lock().unwrap().queue.retain(|a| !shas.contains(&a.sha256));
    }

    /// The next skin to draw, the player's before the launcher's. `None`: the open game keeps the rest waiting.
    fn next(&self, work: &mut Work) -> Option<String> {
        let at = work.queue.iter().position(|a| !a.by_itself).or_else(|| (!(self.deps.playing)()).then_some(0))?;
        let sha = work.queue.remove(at)?.sha256;
        work.drawing.insert(sha.clone());
        Some(sha)
    }

    async fn run(&self) {
        let (mut drawn, mut took) = (0, Duration::ZERO);
        loop {
            let next = {
                let mut work = self.work.lock().unwrap();
                if work.queue.is_empty() {
                    work.workers -= 1;
                    break;
                }
                self.next(&mut work)
            };
            let Some(sha) = next else {
                tokio::time::sleep(PLAYING_POLL).await;
                continue;
            };
            let started = Instant::now();
            let (draw, of) = (self.deps.draw.clone(), sha.clone());
            // (A panic over a file nobody thought of ends here too.)
            let art = tokio::task::spawn_blocking(move || draw(&of)).await.unwrap_or_else(|e| Err(e.to_string()));
            took += started.elapsed();
            drawn += 1;
            if let Err(e) = &art {
                LOG.warn(format!("No pictures of {}: {e}", sha.get(..12).unwrap_or(&sha)));
            }
            // (First: asked for again from here on, it is drawn again.)
            self.work.lock().unwrap().drawing.remove(&sha);
            (self.deps.on_drawn)(sha, art.ok());
        }
        if drawn > 0 {
            LOG.info(format!("Drew the pictures of {drawn} skins in {} ms", took.as_millis()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    /// A service whose skins are drawn once `gate` is let go of; those with an "x" can't be, and a "p" panics.
    fn service(gate: &Arc<Mutex<()>>, playing: &Arc<AtomicBool>) -> (Arc<ArtService>, UnboundedReceiver<(String, bool)>) {
        let (told, drawn) = unbounded_channel();
        let (gate, playing) = (gate.clone(), playing.clone());
        let service = ArtService::new(ArtDeps {
            draw: Arc::new(move |sha| {
                drop(gate.lock());
                assert!(!sha.contains('p'), "a file nobody thought of");
                let image = || Image { width: 1, height: 1, rgba: vec![0; 4] };
                if sha.contains('x') { Err("no model in it".into()) } else { Ok([image(), image(), image()]) }
            }),
            playing: Arc::new(move || playing.load(Ordering::SeqCst)),
            on_drawn: Arc::new(move |sha, art| told.send((sha, art.is_some())).unwrap()),
        });
        (service, drawn)
    }

    fn shas(of: &[&str]) -> Vec<String> {
        of.iter().map(|s| s.to_string()).collect()
    }

    async fn next(drawn: &mut UnboundedReceiver<(String, bool)>, n: usize) -> Vec<(String, bool)> {
        let mut got = Vec::new();
        for _ in 0..n {
            got.push(tokio::time::timeout(Duration::from_secs(20), drawn.recv()).await.unwrap().unwrap());
        }
        got.sort();
        got
    }

    #[tokio::test]
    async fn each_skin_is_told_once_drawn_or_not() {
        let (service, mut drawn) = service(&Arc::default(), &Arc::default());
        service.make(&shas(&["a", "x", "p", "b", "c"]), false);
        let told = next(&mut drawn, 5).await;
        assert_eq!(told, [("a", true), ("b", true), ("c", true), ("p", false), ("x", false)].map(|(s, made)| (s.to_owned(), made)));
        // And again when asked again.
        service.make(&shas(&["a"]), true);
        assert_eq!(next(&mut drawn, 1).await, [("a".to_owned(), true)]);
    }

    #[tokio::test]
    async fn a_cancelled_skin_is_not_drawn_and_one_being_drawn_is_not_drawn_twice() {
        let gate = Arc::new(Mutex::new(()));
        let (service, mut drawn) = service(&gate, &Arc::default());
        let all = shas(&["a", "b", "c", "d"]);
        {
            let shut = gate.lock().unwrap();
            service.make(&all, false);
            // (The first two are begun once the tasks run.)
            let started = Instant::now();
            #[allow(clippy::await_holding_lock)]
            while service.work.lock().unwrap().drawing.len() < 2 {
                assert!(started.elapsed() < Duration::from_secs(20));
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            service.cancel(&all[2..3]);
            service.make(&all[..2], false);
            drop(shut);
        }
        assert_eq!(next(&mut drawn, 3).await, ["a", "b", "d"].map(|s| (s.to_owned(), true)));
        assert!(tokio::time::timeout(Duration::from_millis(100), drawn.recv()).await.is_err());
    }

    #[tokio::test]
    async fn what_is_drawn_by_itself_waits_while_a_game_is_open() {
        let playing = Arc::new(AtomicBool::new(true));
        let (service, mut drawn) = service(&Arc::default(), &playing);
        service.make(&shas(&["a", "b", "c"]), true);
        // The player asks for one of them, and for another.
        service.make(&shas(&["b", "d"]), false);
        assert_eq!(next(&mut drawn, 2).await, ["b", "d"].map(|s| (s.to_owned(), true)));
        assert!(tokio::time::timeout(Duration::from_millis(100), drawn.recv()).await.is_err());
        playing.store(false, Ordering::SeqCst);
        assert_eq!(next(&mut drawn, 2).await, ["a", "c"].map(|s| (s.to_owned(), true)));
    }

    #[test]
    fn every_fighter_has_a_pose() {
        for fighter in &crate::fighters::FIGHTERS {
            assert!(costume_render::has_pose(fighter.name), "{}", fighter.name);
        }
    }
}
