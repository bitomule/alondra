// implements: disk-gate
//! Free disk space as the Mac measures it, and the space files take: what the `Disk` port reads.
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use alondra_engine_ports::disk::Volume;
use std::path::PathBuf;
pub use alondra_engine_ports::disk::{io_no_space, low_lines, recovered_lines, Lines, Room, Space, BOOT_DATA, LOW_DISK_BYTES};

/// The space the files under `path` take on disk, links not followed and a file with several
/// hard links counted once.
#[derive(Debug, Default)]
pub(crate) struct Tally {
    bytes: u64,
    linked: std::collections::HashSet<(u64, u64)>,
}

impl Tally {
    pub fn add(&mut self, meta: &std::fs::Metadata) {
        let file = (meta.dev(), meta.ino());
        if self.linked.contains(&file) {
            return;
        }
        if meta.nlink() > 1 && !meta.is_dir() {
            self.linked.insert(file);
        }
        self.bytes += meta.blocks() * 512;
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// The space deleting `path` now, a file or an empty folder, gives back to the disk: nothing while
/// another hard link keeps it, and of a file that shares its content with a clone only what is not shared.
pub(crate) fn freed_by_deleting(path: &Path, meta: &std::fs::Metadata) -> u64 {
    if meta.is_dir() {
        return meta.blocks() * 512;
    }
    if meta.nlink() > 1 {
        return 0;
    }
    platform::private_bytes(path).filter(|_| meta.is_file()).unwrap_or(meta.blocks() * 512)
}

pub fn space(path: &Path) -> Option<Space> {
    Some(with_usable(free_space(path)?, platform::usable(path)))
}

/// How many entries of one folder are looked at for links.
const ENTRIES_READ: usize = 1024;

pub fn volume(path: &Path) -> Option<Volume> {
    let existing = path.ancestors().find(|folder| folder.exists())?;
    let mounted = platform::mounted(existing)?;
    if !takes_builds(mounted.read_only, mounted.local) {
        return None;
    }
    Some(Volume { mount: mounted.at, space: space(existing)? })
}

/// How a volume is mounted.
struct Mounted {
    at: PathBuf,
    read_only: bool,
    local: bool,
}

/// Whether a build can write to a volume: one on this Mac that is not read-only.
fn takes_builds(read_only: bool, local: bool) -> bool {
    local && !read_only
}

/// Where external volumes are mounted on a Mac.
const VOLUMES: &str = "/Volumes";

/// The mount point under `/Volumes` that `path` is on, when nothing is mounted there.
pub fn unmounted(path: &Path) -> Option<PathBuf> {
    let name = path.strip_prefix(VOLUMES).ok()?.components().next()?;
    let mount = Path::new(VOLUMES).join(name);
    (!mount.exists()).then_some(mount)
}

pub fn links(folder: &Path) -> Vec<PathBuf> {
    let mut found = vec![];
    for (path, kind) in entries(folder) {
        if kind.is_symlink() {
            found.extend(path.is_dir().then_some(path));
        } else if kind.is_dir() && path.file_name().is_some_and(|name| name.as_bytes().starts_with(b".") && name != ".git") {
            found.extend(entries(&path).filter(|(path, kind)| kind.is_symlink() && path.is_dir()).map(|(path, _)| path));
        }
    }
    found.sort();
    found
}

fn entries(folder: &Path) -> impl Iterator<Item = (PathBuf, std::fs::FileType)> {
    std::fs::read_dir(folder).into_iter().flatten().take(ENTRIES_READ).flatten()
        .filter_map(|entry| Some((entry.path(), entry.file_type().ok()?)))
}

/// macOS measures "available for important usage" on the whole APFS container, ignoring a
/// volume's quota, so on a volume with a quota it can exceed the volume's own size. Purgeable
/// space is only what still fits in the volume.
fn with_usable(free: Space, usable: Option<u64>) -> Space {
    let purgeable = usable.map_or(0, |usable| usable.saturating_sub(free.free)).min(free.total.saturating_sub(free.free));
    Space { purgeable, ..free }
}

fn free_space(path: &Path) -> Option<Space> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return None;
    }
    let stats = unsafe { stats.assume_init() };
    let block = stats.f_frsize;
    Some(Space { free: stats.f_bavail as u64 * block, purgeable: 0, total: stats.f_blocks as u64 * block })
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_foundation::{NSNumber, NSString, NSURL, NSURLVolumeAvailableCapacityForImportantUsageKey};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::Path;

    pub(super) fn mounted(path: &Path) -> Option<super::Mounted> {
        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stats = std::mem::MaybeUninit::<libc::statfs>::uninit();
        // SAFETY: the path is NUL-terminated and `stats` has room for what is written.
        if unsafe { libc::statfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
            return None;
        }
        // SAFETY: statfs filled it.
        let stats = unsafe { stats.assume_init() };
        // SAFETY: macOS NUL-terminates the mount point.
        let at = unsafe { std::ffi::CStr::from_ptr(stats.f_mntonname.as_ptr()) };
        Some(super::Mounted {
            at: std::ffi::OsString::from_vec(at.to_bytes().to_vec()).into(),
            read_only: stats.f_flags & libc::MNT_RDONLY as u32 != 0,
            local: stats.f_flags & libc::MNT_LOCAL as u32 != 0,
        })
    }

    /// macOS's "available for important usage": free space plus what it can purge by itself.
    pub fn usable(path: &Path) -> Option<u64> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
        let mut value = None;
        unsafe { url.getResourceValue_forKey_error(&mut value, NSURLVolumeAvailableCapacityForImportantUsageKey) }.ok()?;
        let number = value?.downcast::<NSNumber>().ok()?;
        u64::try_from(number.longLongValue()).ok()
    }

    /// The bytes of the file at `path` that no clone of it shares.
    pub fn private_bytes(path: &Path) -> Option<u64> {
        /// What `getattrlist` writes: its length, and the attribute asked for with no padding.
        #[repr(C, packed(4))]
        struct Answer {
            length: u32,
            bytes: i64,
        }
        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut asked = libc::attrlist {
            bitmapcount: libc::ATTR_BIT_MAP_COUNT,
            reserved: 0,
            commonattr: 0,
            volattr: 0,
            dirattr: 0,
            fileattr: 0,
            forkattr: libc::ATTR_CMNEXT_PRIVATESIZE,
        };
        let mut answer = Answer { length: 0, bytes: 0 };
        // SAFETY: the path is NUL-terminated and `answer` is as long as the length given.
        let failed = unsafe {
            libc::getattrlist(path.as_ptr(), (&raw mut asked).cast(), (&raw mut answer).cast(), size_of::<Answer>(),
                libc::FSOPT_NOFOLLOW | libc::FSOPT_ATTR_CMN_EXTENDED)
        } != 0;
        if failed || (answer.length as usize) < size_of::<Answer>() {
            return None;
        }
        u64::try_from(answer.bytes).ok()
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    pub(super) fn mounted(path: &std::path::Path) -> Option<super::Mounted> {
        let path = path.canonicalize().ok()?;
        let device = std::fs::metadata(&path).ok()?.dev();
        let at = path.ancestors().take_while(|folder| std::fs::metadata(folder).is_ok_and(|meta| meta.dev() == device)).last()?;
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: the path is NUL-terminated and `stats` has room for what is written.
        if unsafe { libc::statvfs(name.as_ptr(), stats.as_mut_ptr()) } != 0 {
            return None;
        }
        // SAFETY: statvfs filled it.
        let read_only = unsafe { stats.assume_init() }.f_flag & libc::ST_RDONLY != 0;
        Some(super::Mounted { at: at.to_path_buf(), read_only, local: true })
    }

    pub fn usable(_path: &std::path::Path) -> Option<u64> {
        None
    }

    pub fn private_bytes(_path: &std::path::Path) -> Option<u64> {
        None
    }
}

#[cfg(test)]
#[path = "disk_tests.rs"]
mod disk_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_free_space_of_a_real_folder_is_what_df_reports() {
        let dir = crate::test_support::Directory::new();
        std::fs::create_dir(&dir).unwrap();
        let measured = space(&dir).unwrap();
        assert!(measured.total > 0 && measured.free > 0 && measured.free <= measured.total, "{measured:?}");
        let df = std::process::Command::new("df").arg("-k").arg(&dir).output().unwrap();
        let line = String::from_utf8_lossy(&df.stdout).lines().nth(1).unwrap().to_owned();
        let available_kb: u64 = line.split_whitespace().nth(3).unwrap().parse().unwrap();
        let difference = (measured.free / 1024).abs_diff(available_kb);
        assert!(difference < 1024 * 1024, "statvfs {} KB, df {available_kb} KB", measured.free / 1024);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_reports_the_space_available_for_important_usage_of_a_real_folder() {
        let dir = crate::test_support::Directory::new();
        std::fs::create_dir(&dir).unwrap();
        let usable = platform::usable(&dir).expect("NSURL gives the volume's capacity for important usage");
        assert!(usable > 0 && usable <= space(&dir).unwrap().total, "{usable}");
    }

    const GB: u64 = 1_000_000_000;

    fn disk(free: f64, purgeable: f64) -> Space {
        Space { free: (free * GB as f64) as u64, purgeable: (purgeable * GB as f64) as u64, total: 500 * GB }
    }

    #[test]
    fn a_volume_with_a_quota_never_counts_more_purgeable_space_than_it_can_hold() {
        let quota = Space { free: 31_442_436_096, purgeable: 0, total: 40 * GB };
        let measured = with_usable(quota, Some(42_562_916_416));
        assert!(measured.usable() <= measured.total, "9 November: a 40 GB Bazel cache volume read 42.6 GB usable and the gate saw 0 B free");
        assert_eq!(measured.usable(), 40 * GB);
        let plain = with_usable(disk(4.8, 0.0), Some(21_400_000_000));
        assert_eq!(plain.purgeable, 16_600_000_000, "a volume without a quota keeps its purgeable space");
        assert_eq!(with_usable(disk(4.8, 0.0), None).purgeable, 0);
    }

    #[test]
    fn a_path_of_a_volume_that_is_not_mounted_names_its_mount_point() {
        assert_eq!(unmounted(Path::new("/Volumes/Alondra-absent-volume/bazel/abc")), Some(PathBuf::from("/Volumes/Alondra-absent-volume")));
        assert_eq!(unmounted(Path::new("/Volumes")), None);
        assert_eq!(unmounted(Path::new("/no/such/alondra/folder")), None, "only volumes under /Volumes are mounted and unmounted");
        let dir = crate::test_support::Directory::new();
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(unmounted(&dir), None);
    }

    #[test]
    fn a_missing_path_has_no_space() {
        assert_eq!(space(Path::new("/no/such/alondra/folder")), None);
    }

}
