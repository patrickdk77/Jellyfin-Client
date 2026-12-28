use super::*;
use crate::offline::place::{bring_file, copy_file, move_into, to_sync};
use crate::offline::{RESERVE, has_downloads, move_all};

fn put(dir: &Path, name: &str, text: &str) {
    let file = dir.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

/// The notes of a title, with the name of its video.
const NOTES: &str = r#"{"file": "file.mkv"}"#;

const ACCOUNT_NOTES: &str = r#"{"user": {"Id": "ann"}}"#;

/// Every file below a folder, by its path.
fn files(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().into_string().unwrap();
        if entry.file_type().unwrap().is_dir() {
            found.extend(files(&entry.path()).into_iter().map(|file| format!("{name}/{file}")));
        } else {
            found.push(name);
        }
    }
    found.sort();
    found
}

const OWN: [&str; 7] = [
    "server/ann/account.json",
    "server/ann/film/Chapter3",
    "server/ann/film/file.mkv",
    "server/ann/film/seek-0.jpg",
    "server/ann/film/subtitles-0.srt",
    "server/ann/film/title.json",
    "server/bob/show/parent.json",
];
/// The user has put these there.
const FOREIGN: [&str; 6] = [
    "Holiday.mkv",
    "server/ann/Holiday/file.mkv.txt",
    "server/ann/film/cover.jpg",
    "server/ann/film/seek-old.jpg",
    "server/notes.txt",
    "title.json",
];

#[test]
fn moving_takes_only_what_the_app_has_made() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("to"));
    for name in OWN.iter().chain(&FOREIGN) {
        put(&from, name, name);
    }
    put(&from, OWN[5], NOTES);
    put(&to, "own.txt", "of the user");
    let told = Mutex::new(Vec::new());
    move_all(&from, &to, root.path(), &|done, all| {
        told.lock().unwrap().push((done, all))
    })
    .unwrap();
    assert_eq!(files(&from), FOREIGN);
    let mut expected = OWN.map(str::to_owned).to_vec();
    expected.insert(0, "own.txt".to_owned());
    assert_eq!(files(&to), expected);
    assert_eq!(fs::read_to_string(to.join(OWN[2])).unwrap(), OWN[2]);
    // The third one is the folder of the user.
    assert_eq!(told.lock().unwrap().last(), Some(&(3, 3)));
}

/// The app can end after every file. The next start does the same again.
#[test]
fn a_move_that_was_interrupted_goes_on() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("to"));
    for name in &OWN {
        put(&from, name, name);
    }
    put(&from, OWN[5], NOTES);
    // The first two files are there, and one of them only by a half.
    put(&to, OWN[1], OWN[1]);
    fs::remove_file(from.join(OWN[1])).unwrap();
    put(&to, OWN[2], "half");
    move_all(&from, &to, root.path(), &|_, _| {}).unwrap();
    assert_eq!(
        (files(&from), files(&to)),
        (Vec::new(), OWN.map(str::to_owned).to_vec())
    );
    assert_eq!(fs::read_to_string(to.join(OWN[2])).unwrap(), OWN[2]);
    // A title that is whole over there was only not deleted here.
    put(&from, "server/ann/film/file.mkv", "rest");
    put(&from, OWN[0], ACCOUNT_NOTES);
    move_all(&from, &to, root.path(), &|_, _| {}).unwrap();
    assert_eq!(fs::read_to_string(to.join(OWN[2])).unwrap(), OWN[2]);
    assert!(files(&from).is_empty());
}

/// Another computer has begun to load the same film to the stick. A half one that is further over there stays.
#[test]
fn a_whole_film_takes_the_place_of_a_half_one() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("to"));
    let whole = r#"{"file": "file.mkv", "state": "Done", "length": 5}"#;
    for (here, there, expected) in [
        ((whole, "file.mkv", "whole"), (NOTES, "file.mkv.part", "ha"), "whole"),
        ((NOTES, "file.mkv.part", "half"), (whole, "file.mkv", "whole"), "whole"),
        ((NOTES, "file.mkv.part", "h"), (NOTES, "file.mkv.part", "half"), "half"),
        // Its notes say that it is whole, and it is not.
        ((whole, "file.mkv", "whole"), (whole, "file.mkv", "who"), "whole"),
    ] {
        for (dir, (notes, name, text)) in [(&from, here), (&to, there)] {
            put(dir, OWN[5], notes);
            put(dir, &format!("server/ann/film/{name}"), text);
        }
        move_all(&from, &to, root.path(), &|_, _| {}).unwrap();
        assert!(files(&from).is_empty(), "{here:?}");
        let there = files(&to.join("server/ann/film"));
        assert_eq!((there.len(), there[1].as_str()), (2, "title.json"));
        let film = to.join("server/ann/film").join(&there[0]);
        assert_eq!(fs::read_to_string(film).unwrap(), expected, "{here:?}");
        fs::remove_dir_all(&to).unwrap();
    }
}

#[test]
fn one_title_that_cannot_move_does_not_hold_up_the_others() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("to"));
    for id in ["a", "b", "c"] {
        put(&from, &format!("server/ann/{id}/title.json"), NOTES);
        put(&from, &format!("server/ann/{id}/file.mkv"), id);
    }
    // Something else has its name.
    put(&to, "server/ann/b", "of the user");
    move_all(&from, &to, root.path(), &|_, _| {}).unwrap_err();
    assert_eq!(files(&from), ["server/ann/b/file.mkv", "server/ann/b/title.json"]);
    assert_eq!(files(&to).len(), 5);
}

/// The disk is pulled out in the middle. The folder that it was mounted in is still there.
#[test]
fn a_disk_that_goes_away_does_not_come_back_as_a_folder() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("disk/to"));
    for id in ["a", "b", "c"] {
        put(&from, &format!("server/ann/{id}/title.json"), NOTES);
    }
    let pull = |done: usize, _: usize| {
        if done == 1 {
            fs::rename(&to, root.path().join("away")).unwrap();
        }
    };
    move_all(&from, &to, root.path(), &pull).unwrap_err();
    let left = files(&from).into_iter().filter(|name| name.ends_with("title.json"));
    assert_eq!(left.count(), 2);
    assert!(!to.exists() && root.path().join("disk").is_dir());
}

/// Two sign-ins can both go on with the same move. Android has no locks that would keep them apart.
#[test]
fn two_moves_do_not_get_in_the_way_of_each_other() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("to"));
    for n in 0..200 {
        put(&from, &format!("server/ann/{n}/title.json"), NOTES);
    }
    let (started, second) = flume::bounded(1);
    thread::scope(|scope| {
        let first = scope.spawn(|| {
            move_all(&from, &to, root.path(), &|done, _| {
                if done == 0 {
                    started.send(()).unwrap();
                    thread::sleep(Duration::from_millis(50));
                }
            })
        });
        second.recv().unwrap();
        move_all(&from, &to, root.path(), &|_, _| {}).unwrap();
        first.join().unwrap().unwrap();
    });
    assert_eq!((files(&from).len(), files(&to).len()), (0, 200));
}

/// Somebody else has moved a file since the list was made.
#[test]
fn a_file_that_has_moved_already_stays_there() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("to"));
    fs::write(&to, "whole").unwrap();
    bring_file(&from, &to).unwrap_err();
    assert_eq!(fs::read_to_string(&to).unwrap(), "whole");
}

/// The other disk can go away before the title is whole there. Then all of it is still here.
#[test]
fn a_copy_leaves_the_file_where_it_was() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("to"));
    fs::write(&from, "film").unwrap();
    copy_file(&from, &to).unwrap();
    assert_eq!(
        [from, to].map(|file| fs::read_to_string(file).unwrap()),
        ["film", "film"]
    );
}

/// Windows writes a file to the disk only for somebody who may change it.
#[test]
fn a_copy_is_opened_for_writing() {
    let root = TempDir::new().unwrap();
    let file = root.path().join("file");
    fs::write(&file, "copy").unwrap();
    to_sync(&file).unwrap().write_all(b"COPY").unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "COPY");
}

/// Folders of the user at the same depth as those of an account.
#[test]
fn a_folder_of_the_user_is_no_account() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("to"));
    let own = [
        "Backup/wallet/account.json",
        "Backup/wallet/keys/key.txt",
        "Backup/wallet/lock",
    ];
    for name in own {
        put(&from, name, "{}");
    }
    fs::create_dir_all(from.join("Backup/empty")).unwrap();
    assert!(!has_downloads(&from));
    put(&from, OWN[5], NOTES);
    assert!(has_downloads(&from));
    move_all(&from, &to, root.path(), &|_, _| {}).unwrap();
    assert_eq!(
        (files(&from), files(&to)),
        (own.map(str::to_owned).to_vec(), vec![OWN[5].to_owned()])
    );
    assert!(from.join("Backup/empty").is_dir());
}

#[test]
fn nothing_moves_to_a_disk_that_is_too_small() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("to"));
    for name in OWN.iter().chain(&FOREIGN) {
        put(&from, name, name);
    }
    put(&from, OWN[5], NOTES);
    for account in ["ann", "bob"] {
        put(&from, &format!("server/{account}/lock"), "");
    }
    let before = files(&from);
    // Only what moves counts, without the files of the user and those of the account.
    let more = OWN[1..5].iter().chain(&OWN[6..]).map(|name| name.len()).sum::<usize>() + NOTES.len();
    let room = |free: u64| move_into(&from, &to, root.path(), &|_| Some(free), &|_, _| {});
    let error = room(RESERVE + more as u64 - 1).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
    assert_eq!((files(&from), files(&to)), (before, Vec::new()));
    assert!(has_downloads(&from) && !has_downloads(&to));
    // What was copied before the app ended does not need room again.
    put(&to, OWN[2], OWN[2]);
    room(RESERVE + (more - OWN[2].len()) as u64).unwrap();
    assert_eq!(
        (files(&from), files(&to)),
        (FOREIGN.map(str::to_owned).to_vec(), OWN.map(str::to_owned).to_vec())
    );
    // There is nothing left that needs room.
    room(0).unwrap();
}

#[test]
fn nothing_moves_away_from_another_window() {
    let root = TempDir::new().unwrap();
    let (from, to) = (root.path().join("from"), root.path().join("to"));
    let window = Offline::open(&from, root.path(), "server", "ann").unwrap();
    put(&from, OWN[2], OWN[2]);
    put(&from, OWN[5], NOTES);
    let error = move_all(&from, &to, root.path(), &|_, _| {}).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::ResourceBusy);
    assert!(has_downloads(&from) && !has_downloads(&to));
    window.close().wait(Duration::from_secs(5));
    move_all(&from, &to, root.path(), &|_, _| {}).unwrap();
    assert!(!has_downloads(&from) && has_downloads(&to));
}

#[test]
#[cfg(unix)]
fn a_folder_that_is_a_link_is_the_same_folder() {
    let root = TempDir::new().unwrap();
    let (real, link) = (root.path().join("real"), root.path().join("link"));
    for name in &OWN {
        put(&real, name, name);
    }
    put(&real, OWN[5], NOTES);
    std::os::unix::fs::symlink(&real, &link).unwrap();
    move_all(&real, &link, root.path(), &|_, _| {}).unwrap();
    assert_eq!(files(&real), OWN);
    // A link inside leads out of the downloads, so nobody goes there.
    let other = root.path().join("other");
    put(&other, "film/title.json", "of somebody else");
    std::os::unix::fs::symlink(&other, real.join("server/link")).unwrap();
    let to = root.path().join("to");
    move_all(&link, &to, root.path(), &|_, _| {}).unwrap();
    assert_eq!(
        (files(&to), files(&other)),
        (OWN.map(str::to_owned).to_vec(), vec!["film/title.json".to_owned()])
    );
}
