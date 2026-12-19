use crate::files::{Entry, Files, Info, Mode};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// The file system of this server.
pub(crate) struct LocalFiles;

/// `None` for a name that is not UTF-8 and for a link to a directory.
fn listed(entry: fs::DirEntry) -> Option<Entry> {
    let name = entry.file_name().into_string().ok()?;
    let directory = entry.file_type().is_ok_and(|kind| kind.is_dir());
    if !directory && entry.path().is_dir() {
        return None;
    }
    Some(Entry { name, directory })
}

fn options(mode: Mode) -> OpenOptions {
    let mut options = OpenOptions::new();
    match mode {
        Mode::New => options.write(true).create_new(true),
        Mode::Replace => options.write(true).create(true).truncate(true),
        Mode::Append => options.append(true).create(true),
    };
    options
}

impl Files for LocalFiles {
    fn info(&self, path: &Path) -> io::Result<Info> {
        fs::metadata(path).map(|found| Info {
            directory: found.is_dir(),
            file: found.is_file(),
            length: found.len(),
            mode: found.permissions().mode(),
            modified: found.modified().ok(),
        })
    }

    fn entries(&self, path: &Path) -> io::Result<Vec<Entry>> {
        let entries = fs::read_dir(path)?.map(|entry| entry.map(listed));
        entries.filter_map(Result::transpose).collect()
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn open(&self, path: &Path, offset: u64) -> io::Result<Box<dyn Read + Send>> {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        Ok(Box::new(file))
    }

    fn write(&self, path: &Path, source: &mut dyn Read, mode: Mode) -> io::Result<u64> {
        let mut file = options(mode).open(path)?;
        io::copy(source, &mut file)
    }

    fn sync(&self, path: &Path) -> io::Result<()> {
        File::open(path).and_then(|file| file.sync_all())
    }

    fn sync_file_systems(&self) {
        // SAFETY: sync(2) takes no argument and touches no memory of this process.
        unsafe { libc::sync() }
    }

    fn make_dir(&self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)
    }

    fn make_dirs(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn hard_link(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::hard_link(from, to)
    }

    fn is_link(&self, path: &Path) -> io::Result<bool> {
        match fs::symlink_metadata(path) {
            Ok(found) => Ok(found.file_type().is_symlink()),
            Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir(path)
    }

    fn remove_tree(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir_all(path)
    }

    fn attribute(&self, path: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
        xattr::get(path, name)
    }

    fn set_attribute(&self, path: &Path, name: &str, value: &[u8]) -> io::Result<()> {
        xattr::set(path, name, value)
    }
}
