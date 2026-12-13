use super::*;
use crate::test_dir::TestDir;

fn folder_at(path: &Path) -> DataFolder {
    DataFolder::resolve(&Environment {
        override_dir: Some(path.to_path_buf()),
        ..Environment::default()
    })
    .unwrap()
}

fn fill(root: &Path) {
    fs::create_dir_all(root.join("models").join("Qwen")).unwrap();
    fs::create_dir_all(root.join("runtimes").join("b1-cpu")).unwrap();
    fs::write(
        root.join("models").join("Qwen").join("a.gguf"),
        vec![7u8; 3 << 20],
    )
    .unwrap();
    fs::write(
        root.join("runtimes")
            .join("b1-cpu")
            .join("llama-server.exe"),
        b"s",
    )
    .unwrap();
    fs::write(root.join("settings.json"), b"{}").unwrap();
    fs::write(root.join("app.lock"), b"").unwrap();
    fs::write(root.join("app.sqlite3"), b"db").unwrap();
}

#[test]
fn a_target_must_be_new_or_empty_and_outside_the_folder() {
    let dir = TestDir::new();
    let folder = folder_at(&dir.path().join("Litebrisk LLM"));
    let root = folder.root().to_path_buf();
    assert!(matches!(
        target(&folder, dir.path()),
        Err(MoveError::Same(_))
    ));
    assert!(matches!(
        target(&folder, &root.join("sub")),
        Err(MoveError::Inside(_))
    ));
    assert!(matches!(
        target(&folder, Path::new("relative")),
        Err(MoveError::Relative(_))
    ));
    let busy = dir.path().join("d");
    fs::create_dir_all(busy.join(FOLDER_NAME)).unwrap();
    fs::write(busy.join(FOLDER_NAME).join("x"), b"x").unwrap();
    assert!(matches!(
        target(&folder, &busy),
        Err(MoveError::NotEmpty(_))
    ));
    let empty = dir.path().join("e");
    fs::create_dir_all(empty.join(FOLDER_NAME)).unwrap();
    assert_eq!(target(&folder, &empty).unwrap(), empty.join(FOLDER_NAME));
    assert_eq!(
        target(&folder, &dir.path().join("f")).unwrap(),
        dir.path().join("f").join(FOLDER_NAME)
    );
}

#[test]
fn a_move_copies_checks_switches_and_then_deletes_the_old_folder() {
    let dir = TestDir::new();
    let old = dir.path().join("profile").join(FOLDER_NAME);
    fill(&old);
    let folder = folder_at(&old);
    let env = Environment {
        local_app_data: Some(dir.path().join("local")),
        user_profile: Some(dir.path().join("profile")),
        ..Environment::default()
    };
    let new = target(&folder, &dir.path().join("d")).unwrap();
    let files = survey(&old).unwrap();
    let total: u64 = files.iter().map(|f| f.size).sum();
    assert_eq!(
        files.len(),
        3,
        "the lock and the database are left to SQLite"
    );
    let mut last = 0;
    copy(&old, &new, &files, &AtomicBool::new(false), |done| {
        last = done
    })
    .unwrap();
    assert_eq!(last, total * 2, "every byte is copied and then checked");
    // The app writes its settings anew in the new folder.
    fs::write(new.join("settings.json"), b"{ \"newer\": true }").unwrap();
    switch(&env, &old, &new).unwrap();

    let moved = DataFolder::resolve(&env).unwrap();
    assert_eq!(moved.root(), new);
    assert_eq!(moved.source(), crate::Source::Moved);

    // A file only the old folder has stays, and so does the folder holding it.
    fs::write(old.join("mine.txt"), b"keep").unwrap();
    let finished = finish(&moved).unwrap();
    assert_eq!(
        finished,
        Finished {
            old: old.clone(),
            kept: 1
        }
    );
    assert!(old.join("mine.txt").is_file());
    assert!(!old.join("models").exists());
    assert!(!old.join("app.sqlite3").exists());
    assert!(!old.join("settings.json").exists());
    assert_eq!(finish(&moved), None, "the note is gone once done");

    // Moving back to the default place removes the pointer.
    fs::remove_file(old.join("mine.txt")).unwrap();
    let back = target(&moved, &dir.path().join("profile")).unwrap();
    let files = survey(&new).unwrap();
    copy(&new, &back, &files, &AtomicBool::new(false), |_| {}).unwrap();
    switch(&env, &new, &back).unwrap();
    let home = DataFolder::resolve(&env).unwrap();
    assert_eq!(home.root(), back);
    assert_eq!(home.source(), crate::Source::Default);
}

#[test]
fn a_cancelled_copy_is_abandoned_and_switches_nothing() {
    let dir = TestDir::new();
    let old = dir.path().join("old");
    fill(&old);
    let folder = folder_at(&old);
    let new = target(&folder, &dir.path().join("d")).unwrap();
    let files = survey(&old).unwrap();
    let cancel = AtomicBool::new(false);
    let result = copy(&old, &new, &files, &cancel, |done| {
        if done > 1 << 20 {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(result, Err(MoveError::Cancelled)));
    abandon(&new);
    assert!(!new.exists());
    assert!(old.join("models").join("Qwen").join("a.gguf").is_file());
}

#[test]
fn a_finish_without_a_note_does_nothing() {
    let dir = TestDir::new();
    let folder = folder_at(&dir.path().join("x"));
    assert_eq!(finish(&folder), None);
    // A note naming a folder that is not a data folder is dropped, never acted on.
    let other = dir.path().join("other");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("settings.json"), b"{}").unwrap();
    fs::write(folder.root().join("settings.json"), b"{}").unwrap();
    fs::write(
        folder.root().join(MOVED_FROM),
        other.to_string_lossy().as_bytes(),
    )
    .unwrap();
    assert_eq!(finish(&folder), None);
    assert!(other.join("settings.json").is_file());
    // Nor is one naming the folder itself.
    fs::write(
        folder.root().join(MOVED_FROM),
        folder.root().to_string_lossy().as_bytes(),
    )
    .unwrap();
    fs::write(folder.root().join("settings.json"), b"{}").unwrap();
    assert_eq!(finish(&folder), None);
    assert!(folder.root().join("settings.json").is_file());
}
