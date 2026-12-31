//! The harness schedules its own independent jobs. Each holds a shared check lock so
//! an exclusive turn drains the whole group, even when the original owner exits first.
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ork_home::create_private;

use crate::{Gate, Holder, Sample, policy::conflict, read, sign, taken};

// Only reap files marked as our own, even if an unrelated file resembles a holder. An empty one is
// from a job that was killed before it could sign: nobody else signs while the writer lock is held.
#[derive(serde::Serialize, serde::Deserialize)]
struct PeerRecord {
    ork_peer: bool,
    #[serde(flatten)]
    job: Holder,
}

pub(super) struct Peer {
    pub marker: File,
    path: PathBuf,
}

impl Drop for Peer {
    fn drop(&mut self) {
        if let Ok(meta) = self.marker.metadata()
            && let Ok(at) = self.path.symlink_metadata()
            && meta.dev() == at.dev()
            && meta.ino() == at.ino()
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Gate {
    fn peer_dir(&self) -> io::Result<PathBuf> {
        let dir = self.directory.join("peers");
        if dir.symlink_metadata()?.is_dir() {
            Ok(dir)
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    }

    pub(super) fn peer_active(&self, pid: u32) -> bool {
        self.peer_dir().is_ok_and(|dir| {
            let path = dir.join(pid.to_string());
            path.symlink_metadata().is_ok_and(|m| m.is_file())
                && File::open(path).is_ok_and(|mut f| {
                    taken(&f).unwrap_or(false)
                        && read::<Holder>(&mut f).is_some_and(|h| h.pid == pid)
                })
        })
    }

    pub(super) fn peers(&self, prune: bool) -> io::Result<Vec<Holder>> {
        let entries = match self.peer_dir().and_then(fs::read_dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        let mut peers = Vec::new();
        for entry in entries {
            let entry = entry?;
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            if !entry.file_type()?.is_file() {
                continue;
            }
            let path = entry.path();
            let mut file = match File::open(&path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                other => other?,
            };
            if taken(&file)? {
                peers.push(
                    read::<Holder>(&mut file)
                        .filter(|h| h.pid == pid)
                        .ok_or(io::ErrorKind::InvalidData)?,
                );
            } else if prune
                && file.metadata()?.len() <= 65_536
                && file.metadata()?.uid() == self.directory.metadata()?.uid()
                && (file.metadata()?.len() == 0
                    || read::<PeerRecord>(&mut file)
                        .is_some_and(|r| r.ork_peer && r.job.pid == pid))
            {
                drop(Peer { marker: file, path });
            }
        }
        Ok(peers)
    }

    // Under the history writer lock, check every live peer before publishing our own marker.
    pub(super) fn register(
        &self,
        job: &Holder,
        worktree: fn(&Path) -> PathBuf,
        (asked, sample): (SystemTime, Sample),
    ) -> Result<Peer, &'static str> {
        let writer = self
            .open("history")
            .map_err(|_| "peer registry unavailable")?;
        writer.try_lock().map_err(|_| "peer registration busy")?;
        if self.queue().first().is_some_and(|t| t.holder != *job) {
            return Err("earlier waiter");
        }
        let peers = self.peers(true).map_err(|_| "unknown peer")?;
        for peer in &peers {
            if peer.harness != job.harness {
                return Err("another harness active");
            }
            if let Some(reason) = conflict(&peer.directory, &job.directory, worktree) {
                return Err(reason);
            }
            // The sample does not show the load of one that came in while it was taken.
            let marker = self.directory.join("peers").join(peer.pid.to_string());
            let since = marker.symlink_metadata().and_then(|it| it.modified());
            if since.is_ok_and(|since| since >= asked) {
                return Err("CPU busy");
            }
        }
        // Bound simultaneous admissions even when several jobs sampled the same idle interval.
        let total = peers.len() + 2;
        if total > (sample.processors / 4).max(2) {
            return Err("CPU busy");
        }
        if (total as u64) > (sample.available_mib / 4096).max(2) {
            return Err("low memory");
        }
        self.publish_peer(job)
            .map_err(|_| "peer registry unavailable")
    }

    fn publish_peer(&self, job: &Holder) -> io::Result<Peer> {
        let dir = self.directory.join("peers");
        create_private(&dir)?;
        let path = self.peer_dir()?.join(job.pid.to_string());
        let marker = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        let mut peer = Peer { marker, path };
        sign(
            &mut peer.marker,
            &PeerRecord {
                ork_peer: true,
                job: job.clone(),
            },
        )?;
        peer.marker.try_lock()?;
        Ok(peer)
    }
}
