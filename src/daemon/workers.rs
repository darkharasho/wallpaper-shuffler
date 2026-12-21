//! Worker threads: one serves Plasma (status checks and applies, in order), one generates
//! thumbnails. Both report back through a `Sink` that feeds the daemon's event channel.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, mpsc};

use crate::core::{ApplyJob, run_apply};
use crate::daemon::state::DaemonEvent;
use crate::imaging::generate_thumbnail;
use crate::plasma::{DependencyStatus, Desktop, NOT_READY_MESSAGE};

pub type Sink = Arc<dyn Fn(DaemonEvent) + Send + Sync>;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub enum DesktopJob {
    CheckDeps,
    Apply(ApplyJob),
}

/// Starts the thread that owns the desktop; jobs run strictly in order.
pub fn spawn_desktop_worker(desktop: Arc<dyn Desktop>, sink: Sink) -> Sender<DesktopJob> {
    let (tx, rx) = channel::<DesktopJob>();
    std::thread::Builder::new()
        .name("desktop".into())
        .spawn(move || {
            for job in rx {
                let ev = match job {
                    DesktopJob::CheckDeps => DaemonEvent::Deps(
                        catch_unwind(AssertUnwindSafe(|| desktop.status())).unwrap_or_else(|_| {
                            DependencyStatus {
                                ready: false,
                                message: NOT_READY_MESSAGE.to_string(),
                            }
                        }),
                    ),
                    DesktopJob::Apply(job) => {
                        let r = catch_unwind(AssertUnwindSafe(|| {
                            run_apply(job, desktop.as_ref(), now_ms())
                        }))
                        .unwrap_or_else(|_| Err("Wallpaper update failed unexpectedly".into()));
                        DaemonEvent::ApplyFinished(r)
                    }
                };
                sink(ev);
            }
        })
        .expect("spawn desktop worker");
    tx
}

pub struct ThumbJob {
    pub r#gen: u64,
    pub source: PathBuf,
    pub dest: PathBuf,
}

pub struct ThumbWorker {
    tx: Sender<ThumbJob>,
    current_gen: Arc<AtomicU64>,
}

impl ThumbWorker {
    pub fn spawn(sink: Sink) -> ThumbWorker {
        let (tx, rx) = mpsc::channel::<ThumbJob>();
        let current_gen = Arc::new(AtomicU64::new(0));
        let watch = current_gen.clone();
        std::thread::Builder::new()
            .name("thumbs".into())
            .spawn(move || {
                let mut dirty = false;
                loop {
                    let job = match rx.try_recv() {
                        Ok(j) => j,
                        Err(mpsc::TryRecvError::Disconnected) => break,
                        Err(mpsc::TryRecvError::Empty) => {
                            // Queue drained: a full-size decode must not stay resident.
                            if std::mem::take(&mut dirty) {
                                // SAFETY: plain libc call with no pointer arguments.
                                unsafe { libc::malloc_trim(0) };
                            }
                            match rx.recv() {
                                Ok(j) => j,
                                Err(_) => break,
                            }
                        }
                    };
                    if job.r#gen != watch.load(Ordering::SeqCst) {
                        continue;
                    }
                    // An existing file is complete (written via rename); report it without
                    // regenerating, so an interrupted generation still reaches the library.
                    let ok = job.dest.exists() || {
                        dirty = true;
                        catch_unwind(AssertUnwindSafe(|| {
                            generate_thumbnail(&job.source, &job.dest).is_ok()
                        }))
                        .unwrap_or(false)
                    };
                    if ok && job.r#gen == watch.load(Ordering::SeqCst) {
                        sink(DaemonEvent::ThumbDone {
                            r#gen: job.r#gen,
                            source: job.source,
                            thumb: job.dest,
                        });
                    }
                }
            })
            .expect("spawn thumbnail worker");
        ThumbWorker { tx, current_gen }
    }

    /// Replaces whatever is queued: older generations are skipped from now on.
    pub fn queue(&self, r#gen: u64, jobs: Vec<(PathBuf, PathBuf)>) {
        self.current_gen.store(r#gen, Ordering::SeqCst);
        for (source, dest) in jobs {
            let _ = self.tx.send(ThumbJob {
                r#gen,
                source,
                dest,
            });
        }
    }

    pub fn cancel(&self) {
        self.current_gen.store(0, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use std::time::Duration;

    fn sink_to(tx: Sender<DaemonEvent>) -> Sink {
        let tx = std::sync::Mutex::new(tx);
        Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        })
    }

    #[test]
    fn desktop_worker_serves_deps_and_applies_in_order() {
        let (_tmp, paths) = temp_home_with_library(1);
        let (tx, rx) = channel();
        let fake = Arc::new(FakeDesktop::new());
        let w = spawn_desktop_worker(fake.clone(), sink_to(tx));
        w.send(DesktopJob::CheckDeps).unwrap();
        w.send(DesktopJob::Apply(ApplyJob {
            source: paths.default_wallpaper_dir.join("a.png"),
            kind: crate::core::ApplyKind::Restore,
            applied_at: 1.0,
            cache_dir: paths.cache_dir.clone(),
        }))
        .unwrap();
        let t = Duration::from_secs(10);
        assert!(matches!(rx.recv_timeout(t).unwrap(), DaemonEvent::Deps(d) if d.ready));
        assert!(matches!(
            rx.recv_timeout(t).unwrap(),
            DaemonEvent::ApplyFinished(Ok(_))
        ));
        assert_eq!(fake.calls().len(), 1);
    }

    #[test]
    fn desktop_worker_reports_apply_errors() {
        let (_tmp, paths) = temp_home_with_library(1);
        let (tx, rx) = channel();
        let w = spawn_desktop_worker(Arc::new(FakeDesktop::failing("boom")), sink_to(tx));
        w.send(DesktopJob::Apply(ApplyJob {
            source: paths.default_wallpaper_dir.join("a.png"),
            kind: crate::core::ApplyKind::Restore,
            applied_at: 1.0,
            cache_dir: paths.cache_dir.clone(),
        }))
        .unwrap();
        let ev = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(ev, DaemonEvent::ApplyFinished(Err("boom".into())));
    }

    #[test]
    fn thumb_worker_generates_reports_existing_and_ignores_stale_or_failed() {
        let (_tmp, paths) = temp_home_with_library(3);
        let src = |n: &str| paths.default_wallpaper_dir.join(n);
        let dst = |n: &str| paths.thumbnail_dir.join(format!("{n}.jpg"));
        std::fs::write(dst("b"), b"already").unwrap();
        std::fs::write(src("bad.png"), b"not an image").unwrap();
        let (tx, rx) = channel();
        let w = ThumbWorker::spawn(sink_to(tx));
        w.queue(
            7,
            vec![
                (src("bad.png"), dst("bad")),
                (src("b.png"), dst("b")),
                (src("a.png"), dst("a")),
            ],
        );
        let done = |n: &str| DaemonEvent::ThumbDone {
            r#gen: 7,
            source: src(&format!("{n}.png")),
            thumb: dst(n),
        };
        // an existing file is reported, not regenerated; the corrupt image is skipped
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), done("b"));
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), done("a"));
        assert!(dst("a").exists());
        assert_eq!(std::fs::read(dst("b")).unwrap(), b"already");
        assert!(!dst("bad").exists());
        // cancelled generations are skipped
        w.queue(9, vec![]);
        w.tx.send(ThumbJob {
            r#gen: 3,
            source: src("c.png"),
            dest: dst("c"),
        })
        .unwrap();
        w.cancel();
        w.tx.send(ThumbJob {
            r#gen: 9,
            source: src("c.png"),
            dest: dst("c"),
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(rx.try_recv().is_err());
        assert!(!dst("c").exists());
    }

    #[test]
    fn requeued_job_reports_a_file_written_by_an_interrupted_generation() {
        let (_tmp, paths) = temp_home_with_library(1);
        let src = paths.default_wallpaper_dir.join("a.png");
        let dst = paths.thumbnail_dir.join("a.jpg");
        let (tx, rx) = channel();
        let w = ThumbWorker::spawn(sink_to(tx));
        // generation 1 is superseded while its job runs: the file lands, no event is sent
        w.queue(1, vec![(src.clone(), dst.clone())]);
        w.queue(2, vec![]);
        let t = Duration::from_secs(10);
        let first = rx.recv_timeout(Duration::from_millis(500));
        if first.is_ok() {
            return; // the job finished before the supersede; nothing interrupted to test
        }
        for _ in 0..100 {
            if dst.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        w.queue(3, vec![(src.clone(), dst.clone())]);
        assert_eq!(
            rx.recv_timeout(t).unwrap(),
            DaemonEvent::ThumbDone {
                r#gen: 3,
                source: src,
                thumb: dst
            }
        );
    }

    #[test]
    fn desktop_worker_survives_a_panicking_status() {
        struct Boom;
        impl Desktop for Boom {
            fn status(&self) -> DependencyStatus {
                panic!("boom")
            }
            fn apply(&self, _: &str, _: &str) -> Result<(), String> {
                Ok(())
            }
        }
        let (tx, rx) = channel();
        let w = spawn_desktop_worker(Arc::new(Boom), sink_to(tx));
        w.send(DesktopJob::CheckDeps).unwrap();
        w.send(DesktopJob::CheckDeps).unwrap();
        let t = Duration::from_secs(10);
        for _ in 0..2 {
            assert!(matches!(rx.recv_timeout(t).unwrap(), DaemonEvent::Deps(d) if !d.ready));
        }
    }
}
