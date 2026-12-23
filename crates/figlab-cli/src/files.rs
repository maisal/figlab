//! Project files. The runner accepts only simple names. Check the boundary
//! again here before using a command argument as a path.

use figlab_runner::{Input, procedure_memory};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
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
fn open_input(folder: &File, name: &str) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, openat};
    // Bind each lookup to its parent. NONBLOCK avoids hanging on a FIFO
    // before we can inspect the file type.
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    Ok(openat(folder, entry(name)?, flags, Mode::empty())?.into())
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
fn open_input(folder: &Path, name: &str) -> io::Result<File> {
    let path = folder.join(entry(name)?);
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

// Inspect all sizes before the first allocation. Keep the Unix directory
// handle for enumeration and reading so a rename cannot redirect access.
pub(super) fn procedures(mut budget: usize) -> io::Result<BTreeMap<String, Vec<u8>>> {
    let folder = match source("procedures") {
        Ok(folder) => folder,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(e),
    };
    let open = |name: &str| -> io::Result<(File, u64)> {
        let file = open_input(&folder, name)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(ErrorKind::InvalidInput.into());
        }
        Ok((file, meta.len()))
    };
    let mut sizes = BTreeMap::new();
    let mut add = |name: &OsStr| -> io::Result<()> {
        if !name.as_encoded_bytes().ends_with(b".figf") {
            return Ok(());
        }
        let name = name.to_str().ok_or(ErrorKind::InvalidData)?;
        let (_, len) = open(name)?;
        let size = procedure_size(len, &mut budget)?;
        sizes.insert(name.to_owned(), size);
        Ok(())
    };
    #[cfg(unix)]
    for item in rustix::fs::Dir::read_from(&folder)? {
        use std::os::unix::ffi::OsStrExt;
        add(OsStr::from_bytes(item?.file_name().to_bytes()))?;
    }
    #[cfg(not(unix))]
    for item in fs::read_dir(folder)? {
        add(&item?.file_name())?;
    }
    sizes
        .into_iter()
        .map(|(name, size)| {
            let (file, _) = open(&name)?;
            Ok((name, read_procedure(file, size)?))
        })
        .collect()
}

pub(super) fn procedure_size(len: u64, remaining: &mut usize) -> io::Result<usize> {
    let error = || {
        io::Error::new(
            ErrorKind::InvalidData,
            "procedure files exceed the memory budget",
        )
    };
    let size = usize::try_from(len).map_err(|_| error())?;
    *remaining = procedure_memory(size)
        .and_then(|cost| remaining.checked_sub(cost))
        .ok_or_else(error)?;
    Ok(size)
}

pub(super) fn read_procedure(file: impl Read, size: usize) -> io::Result<Vec<u8>> {
    read_sized(file, size)
}

fn read_sized(mut file: impl Read, size: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size).map_err(io::Error::other)?;
    bytes.resize(size, 0);
    file.read_exact(&mut bytes)?;
    // Reject growth without resizing the buffer or reading the remainder.
    if file.read(&mut [0])? != 0 {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "file changed during read",
        ));
    }
    Ok(bytes)
}

pub(super) fn list(name: &str) -> io::Result<Vec<String>> {
    let folder = source(name)?;
    let mut names = Vec::new();
    #[cfg(unix)]
    for item in rustix::fs::Dir::read_from(&folder)? {
        use rustix::fs::{AtFlags, FileType, statat};
        let item = item?;
        let file = item.file_name();
        let meta = statat(&folder, file, AtFlags::SYMLINK_NOFOLLOW)?;
        if FileType::from_raw_mode(meta.st_mode) == FileType::RegularFile {
            names.push(
                file.to_str()
                    .map_err(|_| ErrorKind::InvalidData)?
                    .to_owned(),
            );
        }
    }
    #[cfg(not(unix))]
    for item in fs::read_dir(folder)? {
        let item = item?;
        let meta = fs::symlink_metadata(item.path())?;
        if meta.is_file() && !is_link(&meta) {
            names.push(
                item.file_name()
                    .into_string()
                    .map_err(|_| ErrorKind::InvalidData)?,
            );
        }
    }
    Ok(names)
}

pub(super) fn read_file(folder: &str, name: &str, budget: usize) -> io::Result<Input> {
    let file = open_input(&source(folder)?, name)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let modified_ms = match meta.modified()?.duration_since(UNIX_EPOCH) {
        Ok(delta) => delta.as_millis() as i128,
        Err(e) => -(e.duration().as_millis() as i128),
    };
    if meta.len() > budget as u64 {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "file exceeds the import memory budget",
        ));
    }
    let bytes = read_sized(file, meta.len() as usize)?;
    Ok(Input {
        bytes,
        modified_ms: modified_ms.try_into().map_err(|_| ErrorKind::InvalidData)?,
    })
}

pub(super) fn write_svg(name: &str, svg: &[u8], dry_run: bool) -> io::Result<()> {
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

    if dry_run {
        return Ok(());
    }
    replace_file(path, svg, None)
}

pub(super) struct Source {
    pub bytes: Vec<u8>,
    metadata: Metadata,
}

fn open_source(path: &Path, write: bool) -> io::Result<(File, Metadata)> {
    let meta = fs::symlink_metadata(path)?;
    if is_link(&meta) || !meta.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let mut options = File::options();
    options.read(true).write(write);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok((file, meta))
}

pub(super) fn read_source(path: &Path) -> io::Result<Source> {
    let (mut file, metadata) = open_source(path, false)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Source { bytes, metadata })
}

// Catch saves made while formatting. This check and rename are separate
// operations, so concurrent writers still need to coordinate.
fn check_source(path: &Path, original: &Source) -> io::Result<()> {
    let changed = || io::Error::other("source changed during formatting");
    let (mut file, current) = open_source(path, true)?;
    let old = &original.metadata;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (old.dev(), old.ino()) != (current.dev(), current.ino()) {
            return Err(changed());
        }
    }
    if old.permissions() != current.permissions() || current.len() != original.bytes.len() as u64 {
        return Err(changed());
    }
    let mut buffer = [0; 8192];
    for chunk in original.bytes.chunks(buffer.len()) {
        file.read_exact(&mut buffer[..chunk.len()])?;
        if &buffer[..chunk.len()] != chunk {
            return Err(changed());
        }
    }
    if file.read(&mut buffer[..1])? != 0 {
        return Err(changed());
    }
    Ok(())
}

// Never truncate the target or claim an existing temporary file.
pub(super) fn replace_file(path: &Path, bytes: &[u8], source: Option<&Source>) -> io::Result<()> {
    let permissions = source.map(|s| s.metadata.permissions());
    if permissions.as_ref().is_some_and(fs::Permissions::readonly) {
        return Err(ErrorKind::PermissionDenied.into());
    }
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
        let result = file.write_all(bytes).and_then(|_| {
            #[cfg(unix)]
            if let Some(mode) = &permissions {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(mode.mode() & 0o777))?;
            }
            file.sync_all()
        });
        drop(file);
        let result = result.and_then(|_| {
            if let Some(original) = source {
                check_source(path, original)?;
            }
            fs::rename(&temp, path)
        });
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        return result;
    }
    Err(ErrorKind::AlreadyExists.into())
}

#[test]
fn procedures_share_one_budget_and_do_not_read_beyond_the_checked_size() {
    let mut budget = procedure_memory(6).unwrap() + procedure_memory(4).unwrap();
    assert_eq!(procedure_size(6, &mut budget).unwrap(), 6);
    assert!(procedure_size(5, &mut budget).is_err());
    assert!(procedure_size(u64::MAX, &mut budget).is_err());
    assert_eq!(procedure_size(4, &mut budget).unwrap(), 4);
    assert_eq!(budget, 0);
    assert!(procedure_size(0, &mut budget).is_err());
    assert_eq!(read_procedure(&b"text"[..], 4).unwrap(), b"text");
    assert!(read_procedure(&b"text"[..], 5).is_err());
    let mut growing = &b"too long"[..];
    assert!(read_procedure(&mut growing, 3).is_err());
    assert_eq!(growing, b"long");
}

#[test]
fn formatting_leaves_a_changed_or_removed_source_alone() {
    let dir = std::env::temp_dir().join(format!("figlab-stale-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let target = dir.join("file.figc");
    fs::write(&target, b"x=1").unwrap();
    let old = read_source(&target).unwrap();
    let save = || replace_file(&target, b"x = 1\n", Some(&old));
    fs::write(&target, b"x=2").unwrap();
    assert_eq!(
        save().unwrap_err().to_string(),
        "source changed during formatting"
    );
    assert_eq!(fs::read(&target).unwrap(), b"x=2");
    fs::rename(&target, dir.join("backup")).unwrap();
    assert!(save().is_err());
    assert!(!target.exists());
    #[cfg(unix)]
    {
        fs::write(&target, b"x=1").unwrap();
        assert!(save().is_err());
        assert_eq!(fs::read(&target).unwrap(), b"x=1");
        fs::remove_file(&target).unwrap();
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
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
    replace_file(&target, b"new", None).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    assert_eq!(fs::read_to_string(&stale).unwrap(), "earlier");
    assert_eq!(fs::read_to_string(&other).unwrap(), "unrelated");
    assert_eq!(fs::read_dir(&project).unwrap().count(), 3);
    fs::remove_dir_all(project).unwrap();
}
