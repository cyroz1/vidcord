//! Clip-local frame history. Only the decoder thread does I/O.
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Seek as _, SeekFrom, Write},
    os::windows::ffi::OsStrExt,
};
use std::{io::Read, sync::Arc};

// Share only coverage, never pixel storage or an I/O lock, with the UI.
#[derive(Clone, Default)]
pub(super) struct Coverage(Arc<std::sync::Mutex<BTreeMap<i64, (i64, u64)>>>);

impl Coverage {
    pub fn offset(&self, t: f64) -> Option<u64> {
        // Require a bracketing pair observed in a single continuous decode.
        // Identical 10 us tolerance to the decoder, even on VFR sources.
        let target = ((t - 0.00001) * 10_000_000.).ceil() as i64;
        let entries = self.0.lock().ok()?;
        let (_, &(previous, offset)) = entries.range(target..).next()?;
        (previous < target).then_some(offset)
    }
}

const LIMIT: u64 = 768 * 1024 * 1024;
// Long recordings keep only the last half-second of a 60 fps seek.
// At 540 x 304 this uses less than 16 MiB, including the scratch buffer.
const RECENT: usize = 32;

enum Storage {
    Disk(File),
    Ring {
        slots: Vec<(i64, Vec<u8>)>,
        next: usize,
    },
}

pub(super) struct Frames {
    storage: Storage,
    size: [usize; 2],
    // PTS in Media Foundation ticks -> preceding decoded PTS and file offset.
    entries: Coverage,
    bytes: u64,
    appending: bool,
    pub(super) yuv: Vec<u8>,
}

impl Frames {
    pub fn new(size: [usize; 2], entries: Coverage) -> Option<Self> {
        let dir = std::env::temp_dir();
        let path: Vec<_> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        // SAFETY: a terminated path and one writable output. The other outputs are optional.
        let ok = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                path.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || free < LIMIT * 4 {
            return None;
        }
        Some(Self {
            storage: Storage::Disk(tempfile::tempfile_in(dir).ok()?),
            size,
            entries,
            bytes: 0,
            appending: true,
            yuv: vec![0; size[0] * size[1] * 3],
        })
    }

    pub fn recent(size: [usize; 2], entries: Coverage) -> Self {
        Self {
            storage: Storage::Ring {
                slots: Vec::new(),
                next: 0,
            },
            size,
            entries,
            bytes: 0,
            appending: false,
            yuv: vec![0; size[0] * size[1] * 3],
        }
    }

    pub fn rolling(&self) -> bool {
        matches!(self.storage, Storage::Ring { .. })
    }

    pub fn needs(&self, pts: i64) -> bool {
        self.bytes + self.yuv.len() as u64 <= LIMIT
            && !self.entries.0.lock().unwrap().contains_key(&pts)
    }

    pub fn put(&mut self, previous: i64, pts: i64) {
        if previous >= pts || !self.needs(pts) {
            return;
        }
        let file = match &mut self.storage {
            Storage::Disk(file) => file,
            Storage::Ring { slots, next } => {
                let old = if slots.len() < RECENT {
                    slots.push((pts, self.yuv.clone()));
                    None
                } else {
                    let (stamp, pixels) = &mut slots[*next];
                    pixels.copy_from_slice(&self.yuv);
                    Some(std::mem::replace(stamp, pts))
                };
                let mut entries = self.entries.0.lock().unwrap();
                if let Some(old) = old {
                    entries.remove(&old);
                }
                entries.insert(pts, (previous, *next as u64));
                *next = (*next + 1) % RECENT;
                return;
            }
        };
        // During a sequential scan only a lookup moves the file cursor.
        if (!self.appending && file.seek(SeekFrom::Start(self.bytes)).is_err())
            || file.write_all(&self.yuv).is_err()
        {
            self.bytes = LIMIT;
            return;
        }
        self.entries
            .0
            .lock()
            .unwrap()
            .insert(pts, (previous, self.bytes));
        self.appending = true;
        self.bytes += self.yuv.len() as u64;
    }

    pub fn get(&mut self, t: f64, size: [usize; 2]) -> Option<&[u8]> {
        if self.size != size {
            return None;
        }
        let offset = self.entries.offset(t)?;
        let file = match &mut self.storage {
            Storage::Disk(file) => file,
            Storage::Ring { slots, .. } => return Some(&slots.get(offset as usize)?.1),
        };
        self.appending = false;
        file.seek(SeekFrom::Start(offset)).ok()?;
        file.read_exact(&mut self.yuv).ok()?;
        Some(&self.yuv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variable_intervals_and_gaps_never_round_to_a_neighbour() {
        let coverage = Coverage::default();
        coverage.0.lock().unwrap().extend([
            (300_000, (0, 1)),
            (1_200_000, (300_000, 2)),
            (2_500_000, (2_000_000, 3)),
        ]);
        assert_eq!(coverage.offset(0.), None);
        assert_eq!(coverage.offset(0.03), Some(1));
        assert_eq!(coverage.offset(0.030005), Some(1));
        assert_eq!(coverage.offset(0.03002), Some(2));
        assert_eq!(coverage.offset(0.1), Some(2));
        assert_eq!(coverage.offset(0.16), None);
        assert_eq!(coverage.offset(0.2), None);
        assert_eq!(coverage.offset(0.2001), Some(3));
        assert_eq!(coverage.offset(0.26), None);
    }
    #[test]
    fn rolling_history_evicts_coverage_with_pixels() {
        let coverage = Coverage::default();
        let mut frames = Frames::recent([1, 1], coverage.clone());
        for i in 1..=RECENT as i64 * 3 {
            frames.yuv.fill(i as u8);
            frames.put(i * 100_000 - 50_000, i * 100_000);
            let t = i as f64 / 100.;
            assert_eq!(frames.get(t, [1, 1]).unwrap(), &[i as u8; 3]);
            assert!(frames.get(t, [2, 1]).is_none());
            assert!(coverage.offset(t - 0.006).is_none());
            assert!(coverage.offset(t - RECENT as f64 / 100.).is_none());
        }
        assert_eq!(coverage.0.lock().unwrap().len(), RECENT);
    }

    #[test]
    fn cache_is_bounded_and_falls_back_for_other_sizes_and_io_errors() {
        let mut frames = Frames {
            storage: Storage::Disk(tempfile::tempfile().unwrap()),
            size: [1, 1],
            entries: Coverage::default(),
            bytes: 0,
            appending: true,
            yuv: vec![0; 3],
        };
        frames.yuv.copy_from_slice(&[1, 2, 3]);
        frames.put(0, 500_000);
        frames.yuv.copy_from_slice(&[7, 8, 9]);
        frames.put(0, 500_000);
        assert_eq!(frames.get(0.05, [1, 1]), Some([1, 2, 3].as_slice()));
        assert!(frames.get(0.05, [2, 2]).is_none());
        frames.yuv.copy_from_slice(&[4, 5, 6]);
        frames.put(500_000, 1_000_000);
        assert_eq!(frames.get(0.05, [1, 1]), Some([1, 2, 3].as_slice()));
        frames.yuv.copy_from_slice(&[7, 8, 9]);
        frames.put(1_000_000, 1_500_000);
        assert_eq!(frames.get(0.1, [1, 1]), Some([4, 5, 6].as_slice()));
        assert_eq!(frames.get(0.15, [1, 1]), Some([7, 8, 9].as_slice()));
        let Storage::Disk(file) = &frames.storage else {
            unreachable!()
        };
        file.set_len(0).unwrap();
        assert!(frames.get(0.05, [1, 1]).is_none());
        frames.bytes = LIMIT;
        assert!(!frames.needs(700_000));
    }
}
