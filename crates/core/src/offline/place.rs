//! The folder of the downloads: moving it, and the disk that it is on.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use jfc_text::t;

use super::{
    ACCOUNT, Account, LOCK, PARENT, RESERVE, State, TITLE, Title, absent, clear, folder, free_room, is_folder, is_full,
    is_ours, is_taken, lock_file, marks_dir, part_name, read,
};

/// Only one move at a time. A second sign-in can start another one while the first still copies, and Android has no locks
/// for files that would tell.
static MOVING: Mutex<()> = Mutex::new(());

/// How large the disk is that a folder is on, also before the folder exists.
pub fn disk_size(dir: &Path) -> Option<u64> {
    let dir = dir.ancestors().find(|dir| dir.is_dir())?;
    #[cfg(unix)]
    {
        let disk = rustix::fs::statvfs(dir).ok()?;
        Some(disk.f_blocks * disk.f_frsize)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let name: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut size = 0;
        let is_known = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
            )
        };
        (is_known != 0).then_some(size)
    }
}

/// The folders in one of the store that have a name like those of the app. A link is not followed.
fn folders(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let is_plain = entry.file_name().to_str().is_some_and(|name| folder(name).is_ok());
        if is_plain && entry.file_type()?.is_dir() {
            found.push(entry.path());
        }
    }
    Ok(found)
}

/// The notes in a folder, if it belongs to a title or to what titles belong to.
fn notes(dir: &Path) -> Option<&'static str> {
    [TITLE, PARENT].into_iter().find(|name| dir.join(name).is_file())
}

/// The files that the app has made in the folder of a title. The notes say that it is whole, so they come last.
fn own_files(dir: &Path, film: &str) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.file_name().to_str().is_some_and(|name| is_ours(name, film)) {
            found.push(entry.path());
        }
    }
    found.sort_by_key(|file| [TITLE, PARENT].iter().any(|note| file.ends_with(note)));
    Ok(found)
}

/// Whether files can go from one folder to the other without a copy.
fn is_same_disk(from: &Path, to: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let disk = |dir: &Path| fs::metadata(dir).ok().map(|dir| dir.dev());
        disk(from) == disk(to)
    }
    #[cfg(windows)]
    {
        let disk = |dir: &Path| Some(fs::canonicalize(dir).ok()?.components().next()?.as_os_str().to_owned());
        disk(from) == disk(to)
    }
}

/// The folders of the accounts, and those of their titles. The user can have some of his own at the same depth, so only one
/// with notes of the app is an account.
fn inside(dir: &Path) -> io::Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let (mut accounts, mut titles) = (Vec::new(), Vec::new());
    for server in folders(dir)? {
        for account in folders(&server)? {
            let found = folders(&account)?;
            let known = read::<Account>(&account.join(ACCOUNT)).is_some_and(|known| !known.user.id.is_empty());
            if known || found.iter().any(|title| notes(title).is_some()) {
                accounts.push(account);
                titles.extend(found);
            }
        }
    }
    Ok((accounts, titles))
}

/// Whether something in a folder looks like downloads.
pub fn has_downloads(dir: &Path) -> bool {
    inside(dir).is_ok_and(|(_, titles)| titles.iter().any(|title| notes(title).is_some()))
}

/// Opens a copy to get it onto the disk. Windows does that only for a file that may be written.
pub(super) fn to_sync(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).open(path)
}

/// Brings a file to the other folder. On another disk it is a copy, and the first one stays until its title is whole there.
/// So a disk that goes away in the middle never has the only copy of a part.
pub(super) fn bring_file(from: &Path, to: &Path) -> io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    copy_file(from, to)
}

pub(super) fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let size = fs::copy(from, to).inspect_err(|_| {
        // What is there of it only takes the room. Without the other one it can be all that is left.
        if from.exists() {
            let _ = fs::remove_file(to);
        }
    })?;
    to_sync(to)?.sync_all()?;
    if fs::metadata(to)?.len() != size || fs::metadata(from)?.len() != size {
        return Err(io::Error::other(t!("a file was not copied as a whole")));
    }
    Ok(())
}

/// Whether the file of a title is whole, and how much of it is here.
fn progress(dir: &Path) -> (bool, u64) {
    let title = read::<Title>(&dir.join(TITLE)).filter(|title| !title.file.is_empty());
    title.map_or((false, 0), |title| {
        let size = |name: &str| fs::metadata(dir.join(name)).map(|file| file.len()).ok();
        let file = size(&title.file);
        let is_whole = title.state == State::Done && file.is_some() && file == title.length;
        (
            is_whole,
            file.or_else(|| size(&part_name(&title.file))).unwrap_or_default(),
        )
    })
}

/// Whether the other folder has at least as much of a title. Its notes are there before its file, so they do not say that
/// it is whole. Somebody can have taken it along with another computer.
fn is_there(from: &Path, to: &Path) -> bool {
    match (notes(from), notes(to)) {
        (_, None) => false,
        (Some(TITLE), Some(TITLE)) => {
            let ((is_whole, here), (is_there, there)) = (progress(from), progress(to));
            is_there || !is_whole && there >= here
        }
        // A show has only notes and pictures. Without notes here the title has moved, and the app has ended before the rest.
        _ => true,
    }
}

/// Moves a title. It can end at any point and be done again, because the notes go last.
fn move_title(from: &Path, to: &Path) -> io::Result<()> {
    let known = |dir: &Path| read::<Title>(&dir.join(TITLE)).map(|title| title.file);
    // Without notes on both sides the folder is one of the user.
    if notes(to).is_none() && notes(from).is_none() {
        return Ok(());
    }
    let film = known(from).or_else(|| known(to)).unwrap_or_default();
    if !is_there(from, to) {
        if notes(to).is_some() {
            clear(to, &known(to).unwrap_or_default())?;
        }
        // Only this one, because the folder around it is gone together with its disk.
        match fs::create_dir(to) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists || !is_folder(to) => return Err(error),
            _ => {}
        }
        for file in own_files(from, &film)? {
            bring_file(&file, &to.join(file.file_name().unwrap_or_default()))?;
        }
    }
    clear(from, &film)
}

/// How much more has to fit on the other disk for a title.
fn missing(from: &Path, to: &Path) -> io::Result<u64> {
    if notes(from).is_none() || is_there(from, to) {
        return Ok(0);
    }
    let film = read::<Title>(&from.join(TITLE)).map(|title| title.file);
    let size = |file: &Path| fs::metadata(file).map_or(0, |file| file.len());
    let files = own_files(from, &film.unwrap_or_default())?.into_iter();
    let files = files.map(|file| size(&file).saturating_sub(size(&to.join(file.file_name().unwrap_or_default()))));
    Ok(files.sum())
}

/// Moves the downloads of all accounts into another folder. `told` gets how many titles are done, and of how many. They
/// must not be open. What the app has not made stays where it is. `data` is the folder of the settings. The error is
/// `StorageFull` if they do not fit there and `ResourceBusy` if another window has them, and then nothing has moved. After
/// another error the rest has still moved, unless one of the two disks is gone.
pub fn move_all(from: &Path, to: &Path, data: &Path, told: &dyn Fn(usize, usize)) -> io::Result<()> {
    move_into(
        from,
        to,
        data,
        &|to| free_room(to).filter(|_| !is_same_disk(from, to)),
        told,
    )
}

/// The same. `free` says how much room is there if the files have to be copied.
pub(super) fn move_into(
    from: &Path,
    to: &Path,
    data: &Path,
    free: &dyn Fn(&Path) -> Option<u64>,
    told: &dyn Fn(usize, usize),
) -> io::Result<()> {
    let _moving = MOVING.lock().unwrap_or_else(PoisonError::into_inner);
    if !from.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(to)?;
    if fs::canonicalize(from)? == fs::canonicalize(to)? {
        return Ok(());
    }
    let (accounts, titles) = inside(from)?;
    let mut locks = Vec::new();
    for account in &accounts {
        // The first is there while something loads, and the second as long as a window is open.
        let window = marks_dir(data, account.strip_prefix(from).map_err(io::Error::other)?).join(LOCK);
        for lock in [account.join(LOCK), window] {
            if let Some(hold) = lock_file(&lock) {
                if is_taken(&hold) {
                    return Err(io::Error::new(
                        io::ErrorKind::ResourceBusy,
                        t!("another window of the app uses them"),
                    ));
                }
                locks.push(hold);
            }
        }
    }
    let target = |dir: &Path| {
        dir.strip_prefix(from)
            .map(|rest| to.join(rest))
            .map_err(io::Error::other)
    };
    if let Some(free) = free(to) {
        let mut more = 0;
        for title in &titles {
            more += missing(title, &target(title)?)?;
        }
        if more > 0 && more + RESERVE > free {
            return Err(io::Error::new(
                io::ErrorKind::StorageFull,
                t!("there is not enough room"),
            ));
        }
    }
    for account in &accounts {
        fs::create_dir_all(target(account)?)?;
    }
    let mut result = Ok(());
    for (done, title) in titles.iter().enumerate() {
        told(done, titles.len());
        if let Err(error) = move_title(title, &target(title)?) {
            let is_over = is_full(&error) || !from.is_dir() || !to.is_dir();
            result = result.and(Err(error));
            if is_over {
                return result;
            }
        }
    }
    drop(locks);
    for account in &accounts {
        if account.join(ACCOUNT).is_file() {
            bring_file(&account.join(ACCOUNT), &target(account)?.join(ACCOUNT))?;
            absent(fs::remove_file(account.join(ACCOUNT)))?;
        }
        absent(fs::remove_file(account.join(LOCK)))?;
        // They stay if something else is in them.
        let _ = fs::remove_dir(account);
        let _ = account.parent().map(fs::remove_dir);
    }
    told(titles.len(), titles.len());
    result
}
