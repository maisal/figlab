//! Project files. The runner accepts only simple names. Check the boundary
//! again here before using a command argument as a path.

use figlab_runner::Input;
use std::{
    fs::{self, File, Metadata},
    io::{self, ErrorKind, Read, Write},
    path::Path,
    time::UNIX_EPOCH,
};

fn entry(name: &str) -> io::Result<&Path> {
    let path = Path::new(name);
    if path.file_name() != Some(path.as_os_str()) || name.contains([':', '/', '\\']) {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(path)
}

#[cfg(unix)]
pub(super) fn source(name: &str) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open};
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    Ok(open(entry(name)?, flags, Mode::empty())?.into())
}

#[cfg(unix)]
fn open_csv(folder: &str, name: &str) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, openat};
    // Bind each lookup to its parent. NONBLOCK avoids hanging on a FIFO
    // before we can inspect the file type.
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    Ok(openat(source(folder)?, entry(name)?, flags, Mode::empty())?.into())
}

#[cfg(not(unix))]
pub(super) fn source(name: &str) -> io::Result<&Path> {
    let path = entry(name)?;
    let meta = fs::symlink_metadata(path)?;
    if is_link(&meta) || !meta.is_dir() {
        return Err(ErrorKind::NotADirectory.into());
    }
    fs::read_dir(path)?;
    Ok(path)
}

#[cfg(not(unix))]
fn open_csv(folder: &str, name: &str) -> io::Result<File> {
    let path = source(folder)?.join(entry(name)?);
    let meta = fs::symlink_metadata(&path)?;
    if is_link(&meta) || !meta.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    File::open(path)
}

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT also catches directory junctions.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

pub(super) fn read_csv(folder: &str, name: &str) -> io::Result<Input> {
    let mut file = open_csv(folder, name)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let modified_ms = match meta.modified()?.duration_since(UNIX_EPOCH) {
        Ok(delta) => delta.as_millis() as i128,
        Err(e) => -(e.duration().as_millis() as i128),
    };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Input {
        bytes,
        modified_ms: modified_ms.try_into().map_err(|_| ErrorKind::InvalidData)?,
    })
}

pub(super) fn write_svg(name: &str, svg: &[u8]) -> io::Result<()> {
    let path = entry(name)?;
    if !name.ends_with(".svg") {
        return Err(ErrorKind::InvalidInput.into());
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if is_link(&meta) || !meta.is_file() || meta.permissions().readonly() => {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }

    replace_svg(path, svg)
}

// Never truncate the target or claim an existing temporary file.
fn replace_svg(path: &Path, svg: &[u8]) -> io::Result<()> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let pid = std::process::id();
    for attempt in 0..128 {
        let temp = path.with_file_name(if attempt == 0 {
            format!(".figlab-{pid}.tmp")
        } else {
            format!(".figlab-{pid}-{attempt}.tmp")
        });
        let mut file = match options.open(&temp) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            other => other?,
        };
        let result = file.write_all(svg).and_then(|_| file.sync_all());
        drop(file);
        let result = result.and_then(|_| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        return result;
    }
    Err(ErrorKind::AlreadyExists.into())
}

#[test]
fn temporary_file_collisions_leave_other_files_untouched() {
    let pid = std::process::id();
    let project = std::env::temp_dir().join(format!("figlab-temp-test-{pid}"));
    fs::create_dir(&project).unwrap();
    let target = project.join("fig1.svg");
    let stale = project.join(format!(".figlab-{pid}.tmp"));
    let other = project.join(format!(".figlab-{pid}-1.tmp"));
    fs::write(&stale, "earlier").unwrap();
    fs::write(&other, "unrelated").unwrap();
    replace_svg(&target, b"new").unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    assert_eq!(fs::read_to_string(&stale).unwrap(), "earlier");
    assert_eq!(fs::read_to_string(&other).unwrap(), "unrelated");
    assert_eq!(fs::read_dir(&project).unwrap().count(), 3);
    fs::remove_dir_all(project).unwrap();
}
