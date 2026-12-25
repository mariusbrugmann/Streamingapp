//! Stores a torrent in numbered part files. No name from the torrent reaches the disk, and
//! only the parts that are used take up space.

use std::{
    collections::VecDeque,
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use librqbit::{
    ManagedTorrentShared, TorrentMetadata,
    storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage},
};
use media_core::player::FailReason;
use tokio_util::sync::CancellationToken;

pub const PART: u64 = 16 << 20;
/// Files are kept open, because opening one for every block of 16 kB is slow on Windows.
const OPEN_FILES: usize = 32;

/// Which file of the torrent, and which part of it.
type PartId = (usize, u64);

#[derive(Clone)]
pub struct Parts(Arc<Shared>);

struct Shared {
    folder: PathBuf,
    /// Called when a part was added.
    grown: Arc<dyn Fn() + Send + Sync>,
    files: Mutex<Files>,
    used: AtomicU64,
    failed: CancellationToken,
    fault: OnceLock<FailReason>,
}

#[derive(Default)]
struct Files {
    /// The most recently used are last.
    open: VecDeque<(PartId, Arc<File>)>,
    deleted: bool,
}

impl Parts {
    pub fn new(folder: PathBuf, grown: Arc<dyn Fn() + Send + Sync>) -> Parts {
        Parts(Arc::new(Shared {
            folder,
            grown,
            files: Mutex::default(),
            used: AtomicU64::new(0),
            failed: CancellationToken::new(),
            fault: OnceLock::new(),
        }))
    }

    pub fn folder(&self) -> &Path {
        &self.0.folder
    }

    /// In bytes. Every part counts in full, because Windows fills it up to the last write.
    pub fn used(&self) -> u64 {
        self.0.used.load(Ordering::Relaxed)
    }

    /// Cancelled once something could not be written.
    pub fn failed(&self) -> &CancellationToken {
        &self.0.failed
    }

    /// What was wrong with the disk, if anything.
    pub fn fault(&self) -> Option<FailReason> {
        self.0.fault.get().copied()
    }

    /// Nothing more can be written, for this reason. Only the first one counts.
    pub fn fail(&self, e: &io::Error) {
        let _ = self.0.fault.set(match e.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => FailReason::DiskFull,
            _ => FailReason::DiskFault,
        });
        self.0.failed.cancel();
    }

    /// Later writes fail. What cannot be removed now is left in the folder.
    pub fn delete(&self) {
        let mut files = lock(&self.0.files);
        files.deleted = true;
        files.open.clear();
        let _ = std::fs::remove_dir_all(&self.0.folder);
        self.0.used.store(0, Ordering::Relaxed);
    }

    fn file(&self, id: PartId, create: bool) -> io::Result<Arc<File>> {
        let mut files = lock(&self.0.files);
        if files.deleted {
            return Err(io::ErrorKind::NotFound.into());
        }
        if let Some(at) = files.open.iter().position(|(open, _)| *open == id) {
            let entry = files.open.remove(at).expect("the position was just found");
            files.open.push_back(entry.clone());
            return Ok(entry.1);
        }
        let path = self.0.folder.join(format!("{}-{}", id.0, id.1));
        let mut options = File::options();
        options.read(true).write(true);
        let file = match options.open(&path) {
            Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
                let file = options.create_new(true).open(&path)?;
                self.0.used.fetch_add(PART, Ordering::Relaxed);
                (self.0.grown)();
                file
            }
            other => other?,
        };
        let file = Arc::new(file);
        if files.open.len() >= OPEN_FILES {
            files.open.pop_front();
        }
        files.open.push_back((id, file.clone()));
        Ok(file)
    }
}

/// A panic while holding the lock leaves nothing half-changed here.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The pieces of a range: which part, where in it, and how long.
fn split(offset: u64, len: usize) -> impl Iterator<Item = (u64, u64, usize)> {
    let mut done = 0;
    std::iter::from_fn(move || {
        let at = offset + done as u64;
        let n = usize::try_from(PART - at % PART).map_or(len, |room| room.min(len - done));
        done += n;
        (n > 0).then_some((at / PART, at % PART, n))
    })
}

impl TorrentStorage for Parts {
    fn init(&mut self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<()> {
        let created = std::fs::create_dir_all(&self.0.folder);
        Ok(created.inspect_err(|e| self.fail(e))?)
    }

    fn pread_exact(&self, file: usize, offset: u64, mut buf: &mut [u8]) -> anyhow::Result<()> {
        for (part, at, n) in split(offset, buf.len()) {
            let (now, rest) = buf.split_at_mut(n);
            read_at(&*self.file((file, part), false)?, now, at)?;
            buf = rest;
        }
        Ok(())
    }

    fn pwrite_all(&self, file: usize, offset: u64, mut buf: &[u8]) -> anyhow::Result<()> {
        for (part, at, n) in split(offset, buf.len()) {
            let (now, rest) = buf.split_at(n);
            let written = self
                .file((file, part), true)
                .and_then(|file| write_at(&file, now, at));
            if let Err(e) = written {
                if !lock(&self.0.files).deleted {
                    self.fail(&e);
                }
                return Err(e.into());
            }
            buf = rest;
        }
        Ok(())
    }

    fn remove_file(&self, _: usize, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    fn remove_directory_if_empty(&self, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    /// Would reserve space for the whole film.
    fn ensure_file_length(&self, _: usize, _: u64) -> anyhow::Result<()> {
        Ok(())
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(self.clone()))
    }
}

impl StorageFactory for Parts {
    type Storage = Parts;

    fn create(&self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<Parts> {
        Ok(self.clone())
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, at)
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, buf, at)
}

#[cfg(windows)]
fn read_at(file: &File, mut buf: &mut [u8], mut at: u64) -> io::Result<()> {
    while !buf.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_read(file, buf, at)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf = &mut buf[n..];
        at += n as u64;
    }
    Ok(())
}

#[cfg(windows)]
fn write_at(file: &File, mut buf: &[u8], mut at: u64) -> io::Result<()> {
    while !buf.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(file, buf, at)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        buf = &buf[n..];
        at += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> (tempfile::TempDir, Parts) {
        let dir = tempfile::tempdir().unwrap();
        let parts = Parts::new(dir.path().join("1"), Arc::new(|| {}));
        std::fs::create_dir(dir.path().join("1")).unwrap();
        (dir, parts)
    }

    fn names(parts: &Parts) -> Vec<String> {
        let entries = std::fs::read_dir(parts.folder()).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn reads_back_across_a_part_border() {
        let (_dir, parts) = parts();
        let data: Vec<u8> = (0..1 << 20).map(|i: u32| (i % 251) as u8).collect();
        parts.pwrite_all(3, PART - 1000, &data).unwrap();
        let mut back = vec![0; data.len()];
        parts.pread_exact(3, PART - 1000, &mut back).unwrap();
        assert!(back == data);
        assert_eq!(names(&parts), ["3-0", "3-1"]);
        assert_eq!(parts.used(), 2 * PART);
    }

    #[test]
    fn uses_no_more_disk_than_was_written() {
        let (_dir, parts) = parts();
        parts.pwrite_all(0, 5 << 30, &[7; 1 << 20]).unwrap();
        let size: u64 = std::fs::read_dir(parts.folder())
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .sum();
        assert!(size <= PART + (1 << 20), "{size}");
    }

    #[test]
    fn a_missing_part_is_an_error() {
        let (_dir, parts) = parts();
        assert!(parts.pread_exact(0, 0, &mut [0; 4]).is_err());
        assert!(!parts.failed().is_cancelled());
    }

    #[test]
    fn says_what_was_wrong_with_the_disk() {
        for (kind, reason) in [
            (io::ErrorKind::StorageFull, FailReason::DiskFull),
            (io::ErrorKind::QuotaExceeded, FailReason::DiskFull),
            (io::ErrorKind::PermissionDenied, FailReason::DiskFault),
        ] {
            let (_dir, parts) = parts();
            assert_eq!(parts.fault(), None);
            parts.fail(&kind.into());
            // What follows from the first fault says less about it.
            parts.fail(&io::ErrorKind::NotFound.into());
            assert_eq!(parts.fault(), Some(reason));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn notices_a_full_disk() {
        let (_dir, parts) = parts();
        std::os::unix::fs::symlink("/dev/full", parts.folder().join("0-0")).unwrap();
        assert!(parts.pwrite_all(0, 0, &[1]).is_err());
        assert_eq!(parts.fault(), Some(FailReason::DiskFull));
    }

    #[test]
    fn remembers_that_it_could_not_write() {
        let (_dir, parts) = parts();
        std::fs::remove_dir(parts.folder()).unwrap();
        std::fs::write(parts.folder(), "not a folder").unwrap();
        assert!(parts.pwrite_all(0, 0, &[1]).is_err());
        assert!(parts.failed().is_cancelled());
    }

    #[test]
    fn deleted_parts_never_come_back() {
        let (_dir, parts) = parts();
        parts.pwrite_all(0, 0, &[1]).unwrap();
        parts.delete();
        assert!(parts.pwrite_all(0, 0, &[1]).is_err());
        assert!(!parts.folder().exists());
        assert_eq!(parts.used(), 0);
        assert!(!parts.failed().is_cancelled(), "deleting is no fault");
    }

    #[test]
    fn says_when_it_grows() {
        let dir = tempfile::tempdir().unwrap();
        let count = Arc::new(AtomicU64::new(0));
        let counted = count.clone();
        let grown = Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        });
        let parts = Parts::new(dir.path().to_owned(), grown);
        for offset in [0, 5, PART] {
            parts.pwrite_all(0, offset, &[1]).unwrap();
        }
        assert_eq!(count.load(Ordering::Relaxed), 2);
    }
}
