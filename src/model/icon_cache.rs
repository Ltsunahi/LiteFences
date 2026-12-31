//! 小端格式：文件头、u32 条目数，每条为 u32 键长、UTF-8 键、两个 u64 和预乘 BGRA。
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Write},
    path::Path,
};

const MAGIC: &[u8; 8] = b"LFIC\x04\x00\x00\x00";
pub const ICON_SIZE: u32 = 128;
pub const ICON_BYTES: usize = (ICON_SIZE as usize) * (ICON_SIZE as usize) * 4;
const MAX_KEY: usize = 128 * 1024;

struct Entry {
    modified: u64,
    size: u64,
    pixels: Box<[u8; ICON_BYTES]>,
}

#[derive(Default)]
pub struct IconCache {
    entries: HashMap<String, Entry>,
    dirty: bool,
}

impl IconCache {
    pub fn load(path: &Path) -> Self {
        Self::read(path).unwrap_or_default()
    }

    fn read(path: &Path) -> io::Result<Self> {
        let mut file = BufReader::new(File::open(path)?);
        let mut header = [0; 8];
        file.read_exact(&mut header)?;
        if &header != MAGIC {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut cache = Self::default();
        let mut word = [0; 4];
        file.read_exact(&mut word)?;
        for _ in 0..u32::from_le_bytes(word) {
            file.read_exact(&mut word)?;
            let len = u32::from_le_bytes(word) as usize;
            if len > MAX_KEY {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut key = vec![0; len];
            file.read_exact(&mut key)?;
            let key = String::from_utf8(key).map_err(|_| io::ErrorKind::InvalidData)?;
            let mut modified = [0; 8];
            let mut size = [0; 8];
            file.read_exact(&mut modified)?;
            file.read_exact(&mut size)?;
            let mut pixels = Box::new([0; ICON_BYTES]);
            file.read_exact(&mut *pixels)?;
            let entry = Entry {
                modified: u64::from_le_bytes(modified),
                size: u64::from_le_bytes(size),
                pixels,
            };
            if cache.entries.insert(key, entry).is_some() {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        if file.read(&mut word)? != 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(cache)
    }

    pub fn get(&self, path_key: &str, modified_unix: u64, file_size: u64) -> Option<&[u8]> {
        let entry = self.entries.get(path_key)?;
        (entry.modified == modified_unix && entry.size == file_size)
            .then_some(entry.pixels.as_slice())
    }

    pub fn put(&mut self, path_key: String, modified_unix: u64, file_size: u64, bgra: Vec<u8>) {
        if path_key.len() > MAX_KEY {
            return;
        }
        let Ok(pixels) = bgra.into_boxed_slice().try_into() else {
            return;
        };
        self.entries.insert(
            path_key,
            Entry {
                modified: modified_unix,
                size: file_size,
                pixels,
            },
        );
        self.dirty = true;
    }

    pub fn invalidate(&mut self, key: &str) {
        self.dirty |= self.entries.remove(key).is_some();
    }
    pub fn clear(&mut self) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        self.entries.clear();
        self.dirty = true;
        true
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn prune(&mut self, keep_keys: &HashSet<String>) {
        let before = self.entries.len();
        self.entries.retain(|key, _| keep_keys.contains(key));
        self.dirty |= before != self.entries.len();
    }

    pub fn save(&mut self, path: &Path) -> io::Result<()> {
        let tmp = path.with_added_extension("tmp");
        let mut file = BufWriter::new(File::create(&tmp)?);
        file.write_all(MAGIC)?;
        file.write_all(&(self.entries.len() as u32).to_le_bytes())?;
        for (key, entry) in &self.entries {
            file.write_all(&(key.len() as u32).to_le_bytes())?;
            file.write_all(key.as_bytes())?;
            file.write_all(&entry.modified.to_le_bytes())?;
            file.write_all(&entry.size.to_le_bytes())?;
            file.write_all(&*entry.pixels)?;
        }
        file.flush()?;
        drop(file);
        fs::rename(tmp, path)?;
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("lf-icons-{}-{name}.bin", std::process::id()))
    }
    fn sample() -> IconCache {
        let mut c = IconCache::default();
        c.put("桌面".into(), 42, 9, vec![17; ICON_BYTES]);
        c.put("b".into(), 1, 2, vec![3; ICON_BYTES]);
        c
    }
    #[test]
    fn clear_marks_only_nonempty_cache_dirty() {
        let mut empty = IconCache::default();
        assert!(!empty.clear());
        assert!(!empty.is_dirty());

        let mut cache = sample();
        cache.dirty = false;
        assert!(cache.clear());
        assert!(cache.entries.is_empty());
        assert!(cache.is_dirty());
        assert!(!cache.clear());
        assert!(cache.is_dirty());
    }

    #[test]
    fn cleared_cache_replaces_saved_entries() -> io::Result<()> {
        let file = path("clear");
        let mut cache = sample();
        cache.save(&file)?;
        assert!(cache.clear());
        cache.save(&file)?;
        assert!(!cache.is_dirty());
        assert!(IconCache::read(&file)?.entries.is_empty());
        fs::remove_file(file)
    }

    #[test]
    fn rebuild_reloads_pixels_with_unchanged_fingerprint() {
        let mut cache = sample();
        assert_eq!(cache.get("桌面", 42, 9).unwrap()[0], 17);
        assert!(cache.clear());
        assert_eq!(cache.get("桌面", 42, 9), None);
        let updated = vec![23; ICON_BYTES];
        cache.put("桌面".into(), 42, 9, updated.clone());
        assert_eq!(cache.get("桌面", 42, 9), Some(updated.as_slice()));
        assert_eq!(cache.get("b", 1, 2), None);
    }

    #[test]
    fn round_trip_and_prune() {
        let p = path("round");
        let mut c = sample();
        assert!(c.is_dirty());
        c.save(&p).unwrap();
        assert!(!c.is_dirty());
        let mut c = IconCache::load(&p);
        assert_eq!(c.get("桌面", 42, 9), Some(&[17; ICON_BYTES][..]));
        assert_eq!(c.get("b", 1, 2), Some(&[3; ICON_BYTES][..]));
        c.prune(&HashSet::from(["桌面".into(), "b".into()]));
        assert!(!c.is_dirty());
        c.prune(&HashSet::from(["桌面".into()]));
        assert!(c.is_dirty());
        c.save(&p).unwrap();
        let c = IconCache::load(&p);
        assert!(c.get("桌面", 42, 9).is_some());
        assert!(c.get("b", 1, 2).is_none());
        fs::remove_file(p).unwrap();
    }
    #[test]
    fn invalidate_only_requested_icon() {
        let mut c = sample();
        c.dirty = false;
        c.invalidate("missing");
        assert!(!c.is_dirty());
        c.invalidate("桌面");
        assert!(c.is_dirty());
        assert!(c.get("桌面", 42, 9).is_none());
        assert!(c.get("b", 1, 2).is_some());
    }
    #[test]
    fn fingerprint() {
        let c = sample();
        assert!(c.get("桌面", 43, 9).is_none());
        assert!(c.get("桌面", 42, 10).is_none());
    }
    #[test]
    fn invalid_length() {
        let mut c = IconCache::default();
        for len in [0, ICON_BYTES - 1, ICON_BYTES + 1] {
            c.put("x".into(), 0, 0, vec![0; len]);
        }
        assert!(!c.is_dirty() && c.entries.is_empty());
    }
    #[test]
    fn old_cache_is_ignored_and_rebuilt() -> io::Result<()> {
        assert_eq!((ICON_SIZE, ICON_BYTES), (128, 65_536));
        let file = path("legacy");
        for version in [1, 2, 3] {
            let mut header = *b"LFIC\x00\x00\x00\x00\x00\x00\x00\x00";
            header[4] = version;
            fs::write(&file, header)?;
            assert!(IconCache::read(&file).is_err());
        }
        let mut cache = IconCache::load(&file);
        cache.put("new".into(), 1, 2, vec![42; ICON_BYTES]);
        cache.save(&file)?;
        assert!(fs::read(&file)?.starts_with(b"LFIC\x04\x00\x00\x00"));
        assert_eq!(
            IconCache::read(&file)?.get("new", 1, 2).map(<[u8]>::len),
            Some(ICON_BYTES)
        );
        fs::remove_file(file)
    }

    #[test]
    fn corrupt_or_missing() {
        let p = path("corrupt");
        sample().save(&p).unwrap();
        let data = fs::read(&p).unwrap();
        assert_eq!(&data[..8], MAGIC);
        for len in [0, 7, 11, 16, data.len() - 1] {
            fs::write(&p, &data[..len]).unwrap();
            assert!(IconCache::load(&p).entries.is_empty());
        }
        for i in [0, 4, 15, 16] {
            let mut bad = data.clone();
            bad[i] = 255;
            fs::write(&p, bad).unwrap();
            assert!(IconCache::load(&p).entries.is_empty());
        }
        fs::remove_file(&p).unwrap();
        assert!(IconCache::load(&p).entries.is_empty());
        let mut c = sample();
        assert!(c.save(&p.join("missing")).is_err());
        assert!(c.is_dirty());
    }
}
