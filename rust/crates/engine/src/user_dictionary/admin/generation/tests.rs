use super::*;
use crate::user_dictionary::replay::tests::{sql, weight, OPERATIONS_DDL};

fn resources(root: &Path) -> PathBuf {
    let resources = root.join("resources");
    fs::create_dir_all(&resources).unwrap();
    sql(
        &resources.join(assets::MAIN_DICTIONARY),
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
             INSERT INTO tbl_1_n VALUES('ni','n','你',100);",
    );
    crate::dictionary::english::ensure_english_schema(&resources.join(assets::ENGLISH_DICTIONARY))
        .unwrap();
    resources
}

/// `user/dictionaries` 下还剩的暂存目录。
fn stages(user: &Path) -> Vec<String> {
    fs::read_dir(user.join("dictionaries"))
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(STAGE_SUFFIX))
                .collect()
        })
        .unwrap_or_default()
}

/// 目录下名字以 `.incoming` 结尾的项。
fn incoming_entries(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(STAGE_SUFFIX))
        .collect();
    names.sort();
    names
}

fn learn(journal: &Path, word: &str, updated_at: i64) {
    sql(journal, OPERATIONS_DDL);
    sql(
            journal,
            &format!("INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted,updated_at) VALUES('pinyin','ni','{word}','upsert',50,1,{updated_at})"),
        );
}

#[test]
fn a_journal_that_is_not_a_database_does_not_stop_preparation() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    fs::create_dir_all(&user).unwrap();
    let journal = user.join(assets::USER_JOURNAL);
    fs::write(&journal, vec![0u8; 8 * 4096]).unwrap();

    let prepared =
        prepare_runtime_paths(&resources, &user, &root.path().join("cache"), "v1").unwrap();
    assert!(prepared
        .dictionaries
        .join(assets::GENERATION_READY)
        .exists());
    assert!(!journal.exists());
    let moved: Vec<_> = fs::read_dir(&user)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("msime_user.db.corrupt-"))
        .collect();
    assert_eq!(moved.len(), 1, "{moved:?}");
    // 之后写入的日志仍会按原流程回放到代次中。
    learn(&journal, "你", 1);
    prepare_runtime_paths(&resources, &user, &root.path().join("cache"), "v1").unwrap();
}

#[test]
fn content_ids_are_validated_before_anything_is_created() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    for id in ["", "../escape", "a b", "é", &"x".repeat(129)] {
        let error =
            prepare_runtime_paths(&resources, &user, &root.path().join("cache"), id).unwrap_err();
        assert_eq!(error.to_string(), diagnostics::INVALID_RUNTIME_CONTENT_ID);
    }
    assert!(!user.exists());
    let relative = prepare_runtime_paths(
        Path::new("resources"),
        &user,
        &root.path().join("cache"),
        "v1",
    )
    .unwrap_err();
    assert_eq!(
        relative.to_string(),
        diagnostics::RUNTIME_DIRECTORIES_MUST_BE_ABSOLUTE
    );
    assert!(prepare_runtime_paths(
        &resources,
        &user,
        &root.path().join("cache"),
        &"x".repeat(128)
    )
    .is_ok());
}

#[cfg(unix)]
#[test]
fn resource_dictionary_symlinks_are_rejected_before_staging() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let external = root.path().join("external-msime-pinyin.db");
    fs::rename(resources.join(assets::MAIN_DICTIONARY), &external).unwrap();
    symlink(&external, resources.join(assets::MAIN_DICTIONARY)).unwrap();

    let error = prepare_runtime_paths(
        &resources,
        &root.path().join("user"),
        &root.path().join("cache"),
        "v1",
    )
    .unwrap_err();
    assert!(error
        .to_string()
        .starts_with(diagnostics::RUNTIME_COPY_FAILED));
    assert!(!root.path().join("user/dictionaries/v1").exists());
}

#[cfg(unix)]
#[test]
fn user_and_cache_roots_reject_symlinked_directories() {
    use std::os::unix::fs::symlink;

    for linked_name in ["user", "cache"] {
        let root = tempfile::tempdir().unwrap();
        let resources = resources(root.path());
        let outside = tempfile::tempdir().unwrap();
        let user = root.path().join("user");
        let cache = root.path().join("cache");
        symlink(outside.path(), root.path().join(linked_name)).unwrap();

        assert!(prepare_runtime_paths(&resources, &user, &cache, "v1").is_err());
        assert!(!outside.path().join("dictionaries").exists());
    }
}

// test_runtime_isolation.cpp:140-168.
#[test]
fn overlapping_roots_are_rejected_without_creating_directories() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let resource_a = resources(root);
    let reject = |resources: &Path, user: &Path, cache: &Path| {
        let error = prepare_runtime_paths(resources, user, cache, "overlap").unwrap_err();
        assert!(matches!(error, EngineError::InvalidArgument(_)), "{error}");
        assert_eq!(error.to_string(), diagnostics::RUNTIME_ROOTS_OVERLAP);
        assert!(!user.join("dictionaries/overlap").exists());
    };
    reject(
        &resource_a,
        &root.join("same-user-cache"),
        &root.join("same-user-cache"),
    );
    reject(
        &resource_a,
        &root.join("cache-parent/user"),
        &root.join("cache-parent"),
    );
    reject(
        &resource_a,
        &root.join("user-parent"),
        &root.join("user-parent/cache"),
    );
    reject(
        &resource_a,
        &resource_a.join("user"),
        &root.join("separate-cache"),
    );
    reject(
        &resource_a,
        &root.join("separate-user"),
        &resource_a.join("cache"),
    );
    reject(&resource_a, root, &root.join("separate-cache"));
    reject(
        &resource_a,
        &root.join("dotted/../resources/user"),
        &root.join("separate-cache"),
    );
    for created in [
        root.join("same-user-cache"),
        root.join("cache-parent"),
        resource_a.join("user"),
        resource_a.join("cache"),
    ] {
        assert!(!created.exists(), "{}", created.display());
    }
    #[cfg(unix)]
    {
        let alias = root.join("resource-alias");
        std::os::unix::fs::symlink(&resource_a, &alias).unwrap();
        reject(&resource_a, &root.join("alias-user"), &alias.join("cache"));
    }
    // Siblings that share a name prefix do not overlap.
    assert!(prepare_runtime_paths(
        &resource_a,
        &root.join("resources-user"),
        &root.join("resources-cache"),
        "v1"
    )
    .is_ok());
}

#[test]
fn a_new_generation_is_a_replayed_backup_copy_marked_ready() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let original = fs::read(resources.join(assets::MAIN_DICTIONARY)).unwrap();
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    fs::create_dir_all(&user).unwrap();
    learn(&user.join(assets::USER_JOURNAL), "伱", 1);

    let paths = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(paths.dictionaries, user.join("dictionaries/v1"));
    assert!(cache.is_dir());
    assert_eq!(
        fs::read_to_string(paths.dictionary(assets::GENERATION_READY)).unwrap(),
        "v1\n"
    );
    assert!(stages(&user).is_empty());
    assert_eq!(
        weight(
            &paths.dictionary(assets::MAIN_DICTIONARY),
            "SELECT weight FROM tbl_1_n WHERE value='伱'"
        ),
        Some(50)
    );
    assert!(paths.dictionary(assets::ENGLISH_DICTIONARY).is_file());
    assert_eq!(
        fs::read(resources.join(assets::MAIN_DICTIONARY)).unwrap(),
        original
    );

    // Clearing the cache keeps the journal and the working copies.
    fs::remove_dir_all(&cache).unwrap();
    assert!(user.join(assets::USER_JOURNAL).is_file());
    let again = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(again, paths);
}

// test_runtime_isolation.cpp:648-723: learning on a newer generation survives switching back, and a replay failure publishes nothing.
#[test]
fn switching_back_replays_newer_learning_and_a_failed_replay_publishes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let journal = user.join(assets::USER_JOURNAL);
    let v1 = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    learn(&journal, "伱", 1);
    let v2 = prepare_runtime_paths(&resources, &user, &cache, "v2").unwrap();
    assert_eq!(
        weight(
            &v2.dictionary(assets::MAIN_DICTIONARY),
            "SELECT weight FROM tbl_1_n WHERE value='伱'"
        ),
        Some(50)
    );
    learn(&journal, "倪", 2);
    let restored = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(restored, v1);
    assert_eq!(
        weight(
            &v1.dictionary(assets::MAIN_DICTIONARY),
            "SELECT weight FROM tbl_1_n WHERE value='倪'"
        ),
        Some(50)
    );

    let before_failure = fs::read(v2.dictionary(assets::MAIN_DICTIONARY)).unwrap();
    sql(
            &journal,
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight) VALUES('pinyin','@','无效词','upsert',10)",
        );
    let error = prepare_runtime_paths(&resources, &user, &cache, "v3").unwrap_err();
    assert!(matches!(error, EngineError::Failed(_)));
    assert_eq!(
        error.to_string(),
        format!(
            "{}one or more operations failed; changes were rolled back",
            diagnostics::RUNTIME_REPLAY_FAILED
        )
    );
    assert_eq!(
        fs::read(v2.dictionary(assets::MAIN_DICTIONARY)).unwrap(),
        before_failure
    );
    assert!(!user.join("dictionaries/v3").exists());
    assert!(stages(&user).is_empty());
    // A ready generation refuses the same journal as well.
    assert!(prepare_runtime_paths(&resources, &user, &cache, "v2").is_err());
}

#[test]
fn staging_failures_clean_up_and_unknown_incomplete_generations_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let missing = root.path().join("missing-resources");
    fs::create_dir_all(&missing).unwrap();
    let error = prepare_runtime_paths(&missing, &user, &cache, "v1").unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "{}{}",
            diagnostics::RUNTIME_COPY_FAILED,
            missing.join(assets::MAIN_DICTIONARY).display()
        )
    );
    assert_eq!(fs::read_dir(user.join("dictionaries")).unwrap().count(), 0);
    assert!(!missing.join(assets::MAIN_DICTIONARY).exists());

    let incomplete = user.join("dictionaries/v2");
    fs::create_dir_all(&incomplete).unwrap();
    fs::write(incomplete.join(assets::GENERATION_READY), "v2\n").unwrap();
    let error = prepare_runtime_paths(&resources, &user, &cache, "v2").unwrap_err();
    assert_eq!(
        error.to_string(),
        diagnostics::INCOMPLETE_RUNTIME_GENERATION
    );

    let recoverable = user.join("dictionaries/v3");
    fs::create_dir_all(&recoverable).unwrap();
    for name in [assets::BIGRAM_TABLE, assets::TRIGRAM_TABLE] {
        fs::write(recoverable.join(name), b"old partial copy").unwrap();
    }
    for name in [assets::BIGRAM_TABLE, assets::TRIGRAM_TABLE] {
        fs::write(resources.join(name), format!("fresh {name}")).unwrap();
    }
    let prepared = prepare_runtime_paths(&resources, &user, &cache, "v3").unwrap();
    assert!(prepared
        .dictionaries
        .join(assets::GENERATION_READY)
        .is_file());
    assert_eq!(
        fs::read_to_string(prepared.dictionary(assets::BIGRAM_TABLE)).unwrap(),
        "fresh msime-bigram.bin"
    );
    assert_eq!(
        fs::read_to_string(prepared.dictionary(assets::TRIGRAM_TABLE)).unwrap(),
        "fresh msime-trigram.bin"
    );

    let unknown = user.join("dictionaries/v4");
    fs::create_dir_all(&unknown).unwrap();
    fs::write(unknown.join("user-file.txt"), b"keep").unwrap();
    assert_eq!(
        prepare_runtime_paths(&resources, &user, &cache, "v4")
            .unwrap_err()
            .to_string(),
        diagnostics::INCOMPLETE_RUNTIME_GENERATION
    );
    assert!(unknown.join("user-file.txt").is_file());
}

/// 进程在准备途中被杀（iOS 键盘扩展超出内存上限、Android 与 HarmonyOS 退到后台被系统回收）会留下复制到一半的暂存目录。下一次准备照常成功，不再每次都报暂存目录已存在；刚留下的暂存目录分不清是不是另一个进程正在写的，原样留着。
#[test]
fn a_stage_left_by_a_killed_preparation_does_not_block_the_next_one() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let parent = user.join("dictionaries");
    // 旧版本用的固定暂存名，和现在每次尝试各自的暂存名。
    let leftovers = ["v1.incoming", "v1.k3Xq9z.incoming"];
    for leftover in leftovers {
        fs::create_dir_all(parent.join(leftover)).unwrap();
        fs::write(
            parent.join(leftover).join(assets::MAIN_DICTIONARY),
            b"SQLite format 3\0partial",
        )
        .unwrap();
    }
    learn(&user.join(assets::USER_JOURNAL), "伱", 1);

    let paths = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(paths.dictionaries, parent.join("v1"));
    assert_eq!(
        fs::read_to_string(paths.dictionary(assets::GENERATION_READY)).unwrap(),
        "v1\n"
    );
    assert_eq!(
        weight(
            &paths.dictionary(assets::MAIN_DICTIONARY),
            "SELECT weight FROM tbl_1_n WHERE value='伱'"
        ),
        Some(50)
    );
    for leftover in leftovers {
        assert_eq!(
            fs::read(parent.join(leftover).join(assets::MAIN_DICTIONARY)).unwrap(),
            b"SQLite format 3\0partial",
            "{leftover}"
        );
    }
    assert_eq!(
        prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap(),
        paths
    );
}

/// 重置学习数据在把工作主词库挪成 `.msime-pinyin.db.backup.<时间戳>` 之后、新副本改名就位之前被杀：下一次准备把时间戳最新的那份备份放回去、删掉同一时间戳没发布的新副本，学到的词仍在；更旧的备份、以及词库在时出现的备份都不动。
#[test]
fn a_dictionary_left_aside_by_a_killed_reset_is_put_back() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    fs::create_dir_all(&user).unwrap();
    learn(&user.join(assets::USER_JOURNAL), "伱", 1);
    let paths = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    let main = paths.dictionary(assets::MAIN_DICTIONARY);
    let sibling = |name: &str| paths.dictionaries.join(name);
    fs::rename(
        &main,
        sibling(".msime-pinyin.db.backup.1700000000000000000"),
    )
    .unwrap();
    fs::write(
        sibling(".msime-pinyin.db.reset.1700000000000000000"),
        b"fresh copy",
    )
    .unwrap();
    fs::write(sibling(".msime-pinyin.db.backup.999"), b"older").unwrap();

    assert_eq!(
        prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap(),
        paths
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM tbl_1_n WHERE value='伱'"),
        Some(50)
    );
    assert!(!sibling(".msime-pinyin.db.backup.1700000000000000000").exists());
    assert!(!sibling(".msime-pinyin.db.reset.1700000000000000000").exists());
    assert_eq!(
        fs::read(sibling(".msime-pinyin.db.backup.999")).unwrap(),
        b"older"
    );

    let restored = fs::read(&main).unwrap();
    fs::write(
        sibling(".msime-pinyin.db.backup.1800000000000000000"),
        b"newer",
    )
    .unwrap();
    prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(fs::read(&main).unwrap(), restored);
    assert_eq!(
        fs::read(sibling(".msime-pinyin.db.backup.1800000000000000000")).unwrap(),
        b"newer"
    );
}

fn assert_a_legacy_dictionary_left_aside_is_put_back(name: &str, legacy: &str) {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    fs::create_dir_all(&user).unwrap();
    let journal = user.join(assets::USER_JOURNAL);
    learn(&journal, "伱", 1);
    sql(
            &journal,
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,display,user_inserted,updated_at) VALUES('english','zzfixture','Zzfixture','upsert',11,'Zzfixture',1,2)",
        );
    let paths = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    let current = paths.dictionaries.join(name);
    let old = paths.dictionaries.join(legacy);
    fs::rename(&current, &old).unwrap();
    assert_eq!(paths.dictionary(name), old);
    let backup = paths.dictionaries.join(format!(".{legacy}.backup.200"));
    let staged = paths.dictionaries.join(format!(".{legacy}.reset.200"));
    fs::rename(&old, &backup).unwrap();
    fs::write(&staged, b"unpublished synthetic dictionary").unwrap();

    assert_eq!(
        prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap(),
        paths
    );
    assert_eq!(paths.dictionary(name), current);
    assert!(!old.exists());
    assert!(!backup.exists());
    assert!(!staged.exists());
    assert_eq!(
        weight(
            &paths.dictionary(assets::MAIN_DICTIONARY),
            "SELECT weight FROM tbl_1_n WHERE value='伱'"
        ),
        Some(50)
    );
    assert_eq!(
        weight(
            &paths.dictionary(assets::ENGLISH_DICTIONARY),
            "SELECT weight FROM english_words WHERE word='zzfixture' AND display='Zzfixture'"
        ),
        Some(11)
    );
}

/// 旧主词库被挪成备份后，路径解析已看不到旧名，准备仍应找到它。
#[test]
fn a_legacy_main_dictionary_left_aside_by_a_reset_is_put_back() {
    assert_a_legacy_dictionary_left_aside_is_put_back(assets::MAIN_DICTIONARY, "msime.db");
}

/// 英文词库也从旧名备份恢复到现名，继续使用同一套回放路径。
#[test]
fn a_legacy_english_dictionary_left_aside_by_a_reset_is_put_back() {
    assert_a_legacy_dictionary_left_aside_is_put_back(assets::ENGLISH_DICTIONARY, "english.db");
}

/// 重置在把日志挪成 `.msime_user.db.backup.<时间戳>` 之后被杀：日志放回去，学到的词不会因为下一次准备新建了空日志而丢掉。
#[test]
fn a_journal_left_aside_by_a_killed_reset_is_put_back() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    fs::create_dir_all(&user).unwrap();
    let journal = user.join(assets::USER_JOURNAL);
    learn(&journal, "伱", 1);
    prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    fs::rename(
        &journal,
        user.join(".msime_user.db.backup.1700000000000000000"),
    )
    .unwrap();
    fs::write(
        user.join(".msime_user.db.reset.1700000000000000000"),
        b"empty journal",
    )
    .unwrap();

    let paths = prepare_runtime_paths(&resources, &user, &cache, "v2").unwrap();
    assert_eq!(
        weight(&journal, "SELECT count(*) FROM user_dictionary_operations"),
        Some(1)
    );
    assert_eq!(
        weight(
            &paths.dictionary(assets::MAIN_DICTIONARY),
            "SELECT weight FROM tbl_1_n WHERE value='伱'"
        ),
        Some(50)
    );
    assert!(!user
        .join(".msime_user.db.backup.1700000000000000000")
        .exists());
    assert!(!user
        .join(".msime_user.db.reset.1700000000000000000")
        .exists());
}

/// 同一个代次被几方同时准备（iOS 的 App 与键盘扩展、Windows 的 TIP 与 Server、IBus 与 Fcitx5）：每一方都拿到同一个可用的代次，谁也不报错，输掉的一方不留下暂存目录，也不动赢的一方发布的代次。
#[test]
fn concurrent_preparations_of_one_generation_all_succeed() {
    const PREPARERS: usize = 8;
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    fs::write(resources.join(assets::BIGRAM_TABLE), "bigram").unwrap();
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    fs::create_dir_all(&user).unwrap();
    learn(&user.join(assets::USER_JOURNAL), "伱", 1);

    let barrier = std::sync::Barrier::new(PREPARERS);
    let results: Vec<_> = std::thread::scope(|scope| {
        let preparers: Vec<_> = (0..PREPARERS)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    prepare_runtime_paths(&resources, &user, &cache, "v1")
                        .map_err(|error| error.to_string())
                })
            })
            .collect();
        preparers
            .into_iter()
            .map(|preparer| preparer.join().unwrap())
            .collect()
    });
    let generation = user.join("dictionaries/v1");
    for result in &results {
        assert_eq!(result.as_ref().unwrap().dictionaries, generation);
    }
    assert_eq!(
        fs::read_to_string(generation.join(assets::GENERATION_READY)).unwrap(),
        "v1\n"
    );
    assert_eq!(
        weight(
            &generation.join(assets::MAIN_DICTIONARY),
            "SELECT weight FROM tbl_1_n WHERE value='伱'"
        ),
        Some(50)
    );
    assert_eq!(
        fs::read(generation.join(assets::BIGRAM_TABLE)).unwrap(),
        b"bigram"
    );
    let entries: Vec<_> = fs::read_dir(user.join("dictionaries"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["v1"]);
}

/// 清理只删一小时没被写过的暂存目录和已经认领的 `.removing`；代次、名字对不上的目录、普通文件和符号链接都不动。
#[test]
fn only_stages_untouched_for_an_hour_are_swept() {
    let root = tempfile::tempdir().unwrap();
    let parent = root.path().join("dictionaries");
    let directories = [
        "v1.incoming",
        "v1.k3Xq9z.incoming",
        "v2.Ab12cd.removing",
        "v1",
        "a b.incoming",
        "v1.k3.x.incoming",
        "v1..incoming",
        "v1.incoming.bak",
    ];
    for name in directories {
        fs::create_dir_all(parent.join(name)).unwrap();
        fs::write(parent.join(name).join(assets::MAIN_DICTIONARY), b"partial").unwrap();
    }
    fs::write(parent.join("v3.incoming"), b"not a directory").unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("keep"), b"keep").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), parent.join("v4.incoming")).unwrap();
    let names = || {
        let mut names: Vec<_> = fs::read_dir(&parent)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let mut untouched: Vec<String> = [
        "a b.incoming",
        "v1",
        "v1..incoming",
        "v1.incoming.bak",
        "v1.k3.x.incoming",
        "v3.incoming",
    ]
    .map(String::from)
    .to_vec();
    if cfg!(unix) {
        untouched.push("v4.incoming".into());
    }
    untouched.sort();

    // 刚写过的暂存目录可能还有人在写，留着；认领过的不会再被发布，直接删。
    let fresh_stamp = fs::metadata(&parent).unwrap().modified().unwrap();
    sweep_abandoned_stages(&parent, fresh_stamp);
    let mut fresh = untouched.clone();
    fresh.extend(["v1.incoming".into(), "v1.k3Xq9z.incoming".into()]);
    fresh.sort();
    assert_eq!(names(), fresh);

    sweep_abandoned_stages(
        &parent,
        fresh_stamp + ABANDONED_STAGE_AGE + Duration::from_secs(60),
    );
    assert_eq!(names(), untouched);
    assert_eq!(fs::read(outside.path().join("keep")).unwrap(), b"keep");
}

/// 一小时前被丢下的暂存目录和 n-gram 临时副本在下一次准备时删掉，哪怕那次准备走的是已就绪代次的路径。
#[cfg(unix)]
#[test]
fn preparation_sweeps_stages_and_table_copies_abandoned_an_hour_ago() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    let parent = user.join("dictionaries");
    let abandoned = parent.join("v1.k3Xq9z.incoming");
    fs::create_dir_all(&abandoned).unwrap();
    let partial = abandoned.join(assets::MAIN_DICTIONARY);
    fs::write(&partial, b"partial").unwrap();
    let written = fs::metadata(&partial).unwrap().modified().unwrap();
    let long_ago = written - ABANDONED_STAGE_AGE - Duration::from_secs(60);
    let backdate = |path: &Path| {
        fs::File::open(path)
            .unwrap()
            .set_modified(long_ago)
            .unwrap()
    };
    // 目录本身一小时没变、里面的文件却刚写过（正在复制的大词库就是这样），仍算有人在写。
    backdate(&abandoned);
    prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(fs::read(&partial).unwrap(), b"partial");

    // 代次里补 n-gram 表留下的临时副本同理：刚写过的留着，一小时没写过的删掉。
    let copy = parent.join("v1").join("msime-trigram.bin.k3Xq9z.incoming");
    fs::write(&copy, b"partial").unwrap();
    prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert!(copy.is_file());

    backdate(&partial);
    backdate(&abandoned);
    backdate(&copy);
    prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert!(!abandoned.exists());
    assert!(!copy.exists());
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn a_symlinked_generation_marker_is_not_treated_as_ready() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let generation = user.join("dictionaries/v1");
    fs::create_dir_all(&generation).unwrap();
    for name in [assets::MAIN_DICTIONARY, assets::ENGLISH_DICTIONARY] {
        fs::copy(resources.join(name), generation.join(name)).unwrap();
    }
    let outside = tempfile::tempdir().unwrap();
    let marker_target = outside.path().join("marker");
    fs::write(&marker_target, b"v1\n").unwrap();
    symlink(&marker_target, generation.join(assets::GENERATION_READY)).unwrap();

    assert_eq!(
        prepare_runtime_paths(&resources, &user, &cache, "v1")
            .unwrap_err()
            .to_string(),
        diagnostics::INCOMPLETE_RUNTIME_GENERATION
    );
}

#[test]
fn the_backup_copy_includes_committed_wal_content() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let live = Connection::open(resources.join(assets::MAIN_DICTIONARY)).unwrap();
    live.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))
        .unwrap();
    live.execute_batch(
        "PRAGMA wal_autocheckpoint=0; INSERT INTO tbl_1_n VALUES('ni','n','妮',70);",
    )
    .unwrap();
    let paths = prepare_runtime_paths(
        &resources,
        &root.path().join("user"),
        &root.path().join("cache"),
        "v1",
    )
    .unwrap();
    assert_eq!(
        weight(
            &paths.dictionary(assets::MAIN_DICTIONARY),
            "SELECT weight FROM tbl_1_n WHERE value='妮'"
        ),
        Some(70)
    );
}

fn reverse_indexes(database: &Path) -> Vec<String> {
    let connection = Connection::open(database).unwrap();
    let mut statement = connection
            .prepare("SELECT name FROM sqlite_master WHERE type='index' AND name LIKE 'idx_wubi%_value' ORDER BY name")
            .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn generations_get_the_wubi_reverse_index_and_resources_stay_untouched() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    // 只有 wubi86：没有的 wubi98 不会凭空建表或建索引。
    sql(
        &resources.join(assets::MAIN_DICTIONARY),
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER,UNIQUE(key,value));
             INSERT INTO wubi86 VALUES('wqvb','你好',300);",
    );
    let original = fs::read(resources.join(assets::MAIN_DICTIONARY)).unwrap();
    let user = root.path().join("user");
    let cache = root.path().join("cache");

    let paths = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    let main = paths.dictionary(assets::MAIN_DICTIONARY);
    assert_eq!(reverse_indexes(&main), ["idx_wubi86_value"]);
    assert!(reverse_indexes(&paths.dictionary(assets::ENGLISH_DICTIONARY)).is_empty());
    assert_eq!(
        fs::read(resources.join(assets::MAIN_DICTIONARY)).unwrap(),
        original
    );

    sql(&main, "DROP INDEX idx_wubi86_value;");
    // 补建索引只是提速：副本写不进去（磁盘满、只读、被锁）时照常打开代次，只是没有索引。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&main, fs::Permissions::from_mode(0o444)).unwrap();
        let reopened = prepare_runtime_paths(&resources, &user, &cache, "v1");
        fs::set_permissions(&main, fs::Permissions::from_mode(0o644)).unwrap();
        reopened.unwrap();
        assert!(reverse_indexes(&main).is_empty());
    }
    // 旧版本准备的代次没有这个索引：再次打开同一代次时补上。
    prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(reverse_indexes(&main), ["idx_wubi86_value"]);
    // 已有索引时什么也不改。
    let indexed = fs::read(&main).unwrap();
    prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(reverse_indexes(&main), ["idx_wubi86_value"]);
    assert_eq!(fs::read(&main).unwrap(), indexed);
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi86 WHERE value='你好'"),
        Some(300)
    );
}

// test_runtime_isolation.cpp:754-782.
#[test]
fn generation_tables_are_staged_and_later_ones_added_without_replacing() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    fs::write(resources.join(assets::BIGRAM_TABLE), "first").unwrap();
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let paths = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(
        fs::read(paths.dictionary(assets::BIGRAM_TABLE)).unwrap(),
        b"first"
    );
    assert!(!paths.dictionary(assets::TRIGRAM_TABLE).exists());

    fs::write(resources.join(assets::TRIGRAM_TABLE), "third").unwrap();
    fs::write(resources.join(assets::BIGRAM_TABLE), "second").unwrap();
    let paths = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(
        fs::read(paths.dictionary(assets::TRIGRAM_TABLE)).unwrap(),
        b"third"
    );
    assert_eq!(
        fs::read(paths.dictionary(assets::BIGRAM_TABLE)).unwrap(),
        b"first"
    );
    assert!(incoming_entries(&paths.dictionaries).is_empty());
    let fresh = prepare_runtime_paths(&resources, &user, &cache, "v2").unwrap();
    assert_eq!(
        fs::read(fresh.dictionary(assets::BIGRAM_TABLE)).unwrap(),
        b"second"
    );
}

/// 补 n-gram 表时被杀留下的临时副本（旧版本的固定名字和现在的名字）不挡住下一次补表，刚写过的原样留着；一小时没被写过的在之后的清理里删掉，代次里别的文件不动。
#[test]
fn table_copies_left_by_a_killed_preparation_do_not_block_and_are_swept_later() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let generation = prepare_runtime_paths(&resources, &user, &cache, "v1")
        .unwrap()
        .dictionaries;
    let leftovers = [
        "msime-trigram.bin.incoming",
        "msime-trigram.bin.k3Xq9z.incoming",
    ];
    for leftover in leftovers {
        fs::write(generation.join(leftover), b"partial").unwrap();
    }
    let unrelated = [
        "other.incoming",
        "msime-trigram.bin.k3.x.incoming",
        "msime-trigram.bin..incoming",
        "msime-trigram.bin.incoming.bak",
    ];
    for name in unrelated {
        fs::write(generation.join(name), b"keep").unwrap();
    }
    fs::create_dir(generation.join("msime-bigram.bin.Ab12cd.incoming")).unwrap();
    fs::write(resources.join(assets::TRIGRAM_TABLE), "third").unwrap();

    prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(
        fs::read(generation.join(assets::TRIGRAM_TABLE)).unwrap(),
        b"third"
    );
    for leftover in leftovers {
        assert_eq!(fs::read(generation.join(leftover)).unwrap(), b"partial");
    }

    let fresh_stamp = fs::metadata(&generation).unwrap().modified().unwrap();
    sweep_abandoned_copies(
        &generation,
        fresh_stamp + ABANDONED_STAGE_AGE + Duration::from_secs(60),
    );
    for leftover in leftovers {
        assert!(!generation.join(leftover).exists(), "{leftover}");
    }
    for name in unrelated {
        assert_eq!(fs::read(generation.join(name)).unwrap(), b"keep", "{name}");
    }
    assert!(generation.join("msime-bigram.bin.Ab12cd.incoming").is_dir());
    for name in [
        assets::MAIN_DICTIONARY,
        assets::ENGLISH_DICTIONARY,
        assets::GENERATION_READY,
        assets::TRIGRAM_TABLE,
    ] {
        assert!(generation.join(name).is_file(), "{name}");
    }
}

/// 后来的版本开始随资源发布一张 n-gram 表，几个进程同时打开同一个已就绪的代次、同时补这张表：每一方都成功，就位的表与资源逐字节一致，谁也不会把别人写到一半的副本改名就位，也不留下临时文件。
#[test]
fn concurrent_preparations_add_a_newly_shipped_table_once() {
    const PREPARERS: usize = 8;
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let generation = prepare_runtime_paths(&resources, &user, &cache, "v1")
        .unwrap()
        .dictionaries;
    // 大到复制要花一点时间，几方的复制才会互相重叠。
    let table: Vec<u8> = (0..8 * 1024 * 1024u32).map(|index| index as u8).collect();
    fs::write(resources.join(assets::TRIGRAM_TABLE), &table).unwrap();

    let barrier = std::sync::Barrier::new(PREPARERS);
    let results: Vec<_> = std::thread::scope(|scope| {
        let preparers: Vec<_> = (0..PREPARERS)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    prepare_runtime_paths(&resources, &user, &cache, "v1")
                        .map_err(|error| error.to_string())
                })
            })
            .collect();
        preparers
            .into_iter()
            .map(|preparer| preparer.join().unwrap())
            .collect()
    });
    for result in &results {
        assert_eq!(result.as_ref().unwrap().dictionaries, generation);
    }
    assert!(fs::read(generation.join(assets::TRIGRAM_TABLE)).unwrap() == table);
    assert!(incoming_entries(&generation).is_empty());
}

/// 发布把五笔码表拆进 `msime-wubi.db` 后，准备代次要把它并回工作主词库：日志里的五笔行照常回放，不会让整个代次因为缺表被拒；索引与 rowid 原样保留；再次准备已就绪的代次时不重复导入。
#[test]
fn split_wubi_tables_are_merged_into_the_generation_before_replay() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    sql(
            &resources.join(assets::WUBI_DICTIONARY),
            "CREATE TABLE wubi86(\"key\" TEXT NOT NULL,\"value\" TEXT NOT NULL,\"weight\" INTEGER NOT NULL DEFAULT 0,UNIQUE(\"key\",\"value\"));
             CREATE INDEX idx_wubi86_key_weight ON wubi86(\"key\",\"weight\" DESC);
             CREATE TABLE wubi98(\"key\" TEXT NOT NULL,\"value\" TEXT NOT NULL,\"weight\" INTEGER NOT NULL DEFAULT 0,UNIQUE(\"key\",\"value\"));
             INSERT INTO wubi86(rowid,\"key\",\"value\",weight) VALUES(7,'wqvb','你好',100),(3,'aaaa','工',90);
             INSERT INTO wubi98 VALUES('wqvb','你好',80);",
        );
    let user = root.path().join("user");
    let journal = user.join(assets::USER_JOURNAL);
    fs::create_dir_all(&user).unwrap();
    sql(&journal, OPERATIONS_DDL);
    sql(
            &journal,
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted,updated_at) VALUES
               ('wubi','wqvb','合成五笔','upsert',9,1,1),
               ('wubi98','wqvb','你好','upsert',99,1,2),
               ('wubixsj','ent','力','upsert',77,1,3)",
        );
    let cache = root.path().join("cache");
    // 码表是还没有新世纪表的旧发布：日志里的 `wubixsj` 行跳过，代次照常就绪。
    let paths = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    let main = paths.dictionary(assets::MAIN_DICTIONARY);
    assert_eq!(
        weight(
            &main,
            "SELECT count(*) FROM sqlite_master WHERE name='wubixsj'"
        ),
        Some(0)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi86 WHERE value='合成五笔'"),
        Some(9)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi98 WHERE value='你好'"),
        Some(99)
    );
    assert_eq!(
        weight(&main, "SELECT rowid FROM wubi86 WHERE value='你好'"),
        Some(7)
    );
    assert_eq!(
        weight(
            &main,
            "SELECT count(*) FROM sqlite_master WHERE name='idx_wubi86_key_weight'"
        ),
        Some(1)
    );
    // 只读资源不变。
    assert_eq!(
        weight(
            &resources.join(assets::WUBI_DICTIONARY),
            "SELECT count(*) FROM wubi86"
        ),
        Some(2)
    );
    assert!(!paths.dictionary(assets::WUBI_DICTIONARY).exists());

    let again = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    assert_eq!(
        weight(
            &again.dictionary(assets::MAIN_DICTIONARY),
            "SELECT count(*) FROM wubi86"
        ),
        Some(3)
    );
}

/// 资源目录不带 `msime-wubi.db`（macOS 发布包改为按需下载）：准备代次时五笔行跳过、代次照常就绪；宿主交来下载的码表后，建会话时并进工作主词库并补上日志里的五笔行，再来一次什么也不做。
#[test]
fn a_downloaded_wubi_dictionary_is_merged_into_a_generation_prepared_without_one() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    assert!(!resources.join(assets::WUBI_DICTIONARY).exists());
    let user = root.path().join("user");
    fs::create_dir_all(&user).unwrap();
    let journal = user.join(assets::USER_JOURNAL);
    sql(&journal, OPERATIONS_DDL);
    sql(
            &journal,
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted,updated_at) VALUES
               ('wubi','wqvb','合成五笔','upsert',9,1,1),
               ('wubi98','wqvb','你好','upsert',99,1,2),
               ('wubixsj','ent','力','upsert',77,1,3)",
        );
    let cache = root.path().join("cache");
    let paths = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap();
    let main = paths.dictionary(assets::MAIN_DICTIONARY);
    assert_eq!(
        weight(
            &main,
            "SELECT count(*) FROM sqlite_master WHERE name IN ('wubi86','wubi98')"
        ),
        Some(0)
    );

    let pack = root.path().join("resource-packs").join("wubi");
    fs::create_dir_all(&pack).unwrap();
    let downloaded = pack.join(assets::WUBI_DICTIONARY);
    sql(
            &downloaded,
            "CREATE TABLE wubi86(\"key\" TEXT NOT NULL,\"value\" TEXT NOT NULL,\"weight\" INTEGER NOT NULL DEFAULT 0,UNIQUE(\"key\",\"value\"));
             CREATE TABLE wubi98(\"key\" TEXT NOT NULL,\"value\" TEXT NOT NULL,\"weight\" INTEGER NOT NULL DEFAULT 0,UNIQUE(\"key\",\"value\"));
             INSERT INTO wubi86 VALUES('aaaa','工',90);
             INSERT INTO wubi98 VALUES('wqvb','你好',80);",
        );
    // 不是 `msime-wubi.db` 的文件不认。
    let renamed = pack.join("other.db");
    fs::copy(&downloaded, &renamed).unwrap();
    assert!(!merge_downloaded_wubi(&paths, &renamed).unwrap());
    assert!(
        !merge_downloaded_wubi(&paths, &pack.join("missing").join(assets::WUBI_DICTIONARY))
            .unwrap()
    );

    assert!(merge_downloaded_wubi(&paths, &downloaded).unwrap());
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi86 WHERE value='合成五笔'"),
        Some(9)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi98 WHERE value='你好'"),
        Some(99)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi86 WHERE value='工'"),
        Some(90)
    );
    // 下载的码表不变；已有五笔表时不再导入。
    assert_eq!(weight(&downloaded, "SELECT count(*) FROM wubi86"), Some(1));
    assert!(!merge_downloaded_wubi(&paths, &downloaded).unwrap());
    assert_eq!(weight(&main, "SELECT count(*) FROM wubi86"), Some(2));

    // 代次里的 86/98 来自没有新世纪表的旧码表；之后下载的码表带着 `wubixsj`：只补这一张（连同索引），已有的表和学到的权重不动，日志里的新世纪行这时才写进去。
    assert_eq!(
        weight(
            &main,
            "SELECT count(*) FROM sqlite_master WHERE name='wubixsj'"
        ),
        Some(0)
    );
    let newer_pack = root.path().join("resource-packs").join("wubi-newer");
    fs::create_dir_all(&newer_pack).unwrap();
    let newer = newer_pack.join(assets::WUBI_DICTIONARY);
    sql(
            &newer,
            "CREATE TABLE wubi86(\"key\" TEXT NOT NULL,\"value\" TEXT NOT NULL,\"weight\" INTEGER NOT NULL DEFAULT 0,UNIQUE(\"key\",\"value\"));
             CREATE TABLE wubi98(\"key\" TEXT NOT NULL,\"value\" TEXT NOT NULL,\"weight\" INTEGER NOT NULL DEFAULT 0,UNIQUE(\"key\",\"value\"));
             CREATE TABLE wubixsj(\"key\" TEXT NOT NULL,\"value\" TEXT NOT NULL,\"weight\" INTEGER NOT NULL DEFAULT 0,UNIQUE(\"key\",\"value\"));
             CREATE INDEX idx_wubixsj_key_weight ON wubixsj(\"key\",\"weight\");
             INSERT INTO wubi86 VALUES('aaaa','式',1);
             INSERT INTO wubixsj VALUES('ent','力',50),('lll','男',40);",
        );
    assert!(lacks_split_wubi_tables(&main, &newer).unwrap());
    assert!(!lacks_split_wubi_tables(&main, &downloaded).unwrap());
    assert!(merge_downloaded_wubi(&paths, &newer).unwrap());
    assert_eq!(
        weight(&main, "SELECT weight FROM wubixsj WHERE value='力'"),
        Some(77)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM wubixsj WHERE value='男'"),
        Some(40)
    );
    assert_eq!(
            weight(
                &main,
                "SELECT count(*) FROM sqlite_master WHERE type='index' AND name='idx_wubixsj_key_weight'"
            ),
            Some(1)
        );
    assert_eq!(weight(&main, "SELECT count(*) FROM wubi86"), Some(2));
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi86 WHERE value='合成五笔'"),
        Some(9)
    );
    assert!(!lacks_split_wubi_tables(&main, &newer).unwrap());
    assert!(!merge_downloaded_wubi(&paths, &newer).unwrap());
    // 代次就是资源目录（只读布局）时不写。
    let read_only = RuntimePaths {
        dictionaries: paths.resources.clone(),
        ..paths.clone()
    };
    assert!(!merge_downloaded_wubi(&read_only, &downloaded).unwrap());
}

/// 宿主在建会话之前、在输入线程之外先调 `host::merge_downloaded_wubi_dictionary`（安卓的 `msime_client_prepare_session`）：码表并进去、日志里的五笔行补上，之后建会话的 `session_options` 看到表都在，什么也不写，输入线程上不再有几十秒的并表。
#[test]
fn merging_ahead_of_the_session_leaves_nothing_for_session_options() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    fs::create_dir_all(&user).unwrap();
    sql(&user.join(assets::USER_JOURNAL), OPERATIONS_DDL);
    sql(
            &user.join(assets::USER_JOURNAL),
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted,updated_at) VALUES('wubi','wqvb','合成五笔','upsert',9,1,1)",
        );
    let mut options = crate::host::prepare_options(
        resources.to_str().unwrap(),
        user.to_str().unwrap(),
        root.path().join("cache").to_str().unwrap(),
        "v1",
    )
    .unwrap();
    let pack = root.path().join("resource-packs").join("wubi");
    fs::create_dir_all(&pack).unwrap();
    let downloaded = pack.join(assets::WUBI_DICTIONARY);
    sql(
            &downloaded,
            "CREATE TABLE wubi86(\"key\" TEXT NOT NULL,\"value\" TEXT NOT NULL,\"weight\" INTEGER NOT NULL DEFAULT 0,UNIQUE(\"key\",\"value\"));
             INSERT INTO wubi86 VALUES('aaaa','工',90);",
        );
    let downloaded = downloaded.to_str().unwrap().to_owned();
    let main = Path::new(&options.dictionaries).join(assets::MAIN_DICTIONARY);

    // 没有码表路径时两个入口都什么也不做。
    assert!(!crate::host::merge_downloaded_wubi_dictionary(&options).unwrap());
    assert!(!crate::host::downloaded_wubi_merge_pending(&options, "").unwrap());
    assert!(crate::host::downloaded_wubi_merge_pending(&options, &downloaded).unwrap());

    options.wubi_dictionary = downloaded.clone();
    assert!(crate::host::merge_downloaded_wubi_dictionary(&options).unwrap());
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi86 WHERE value='合成五笔'"),
        Some(9)
    );
    assert!(!crate::host::downloaded_wubi_merge_pending(&options, &downloaded).unwrap());
    assert!(!crate::host::merge_downloaded_wubi_dictionary(&options).unwrap());

    // 建会话不再写主词库：文件的修改计数（`PRAGMA data_version` 看不到同一连接之外的写，这里比文件头的 change counter）不变。
    let change_counter = || {
        let bytes = fs::read(&main).unwrap();
        u32::from_be_bytes(bytes[24..28].try_into().unwrap())
    };
    let before = change_counter();
    crate::host::options::session_options(&options).unwrap();
    assert_eq!(change_counter(), before);
    assert_eq!(weight(&main, "SELECT count(*) FROM wubi86"), Some(2));
}

/// 已有 86/98 的代次补进新世纪表之后回放失败（这里用一行存不进去的拼音键代替被锁住、超时这类失败）：表已经提交了，下一次建会话仍要再回放，日志里的新世纪个人词才写得进去；回放成功后不再重复。
#[test]
fn a_failed_replay_after_merging_a_table_is_retried_on_the_next_session() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    fs::create_dir_all(&user).unwrap();
    let journal = user.join(assets::USER_JOURNAL);
    sql(&journal, OPERATIONS_DDL);
    sql(
            &journal,
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted,updated_at) VALUES('wubixsj','ent','力','upsert',77,1,1)",
        );
    let paths = prepare_runtime_paths(&resources, &user, &root.path().join("cache"), "v1").unwrap();
    let main = paths.dictionary(assets::MAIN_DICTIONARY);
    let table = "(\"key\" TEXT NOT NULL,\"value\" TEXT NOT NULL,\"weight\" INTEGER NOT NULL DEFAULT 0,UNIQUE(\"key\",\"value\"))";
    let older = root.path().join("older");
    fs::create_dir_all(&older).unwrap();
    sql(
        &older.join(assets::WUBI_DICTIONARY),
        &format!("CREATE TABLE wubi86{table}; CREATE TABLE wubi98{table};"),
    );
    assert!(merge_downloaded_wubi(&paths, &older.join(assets::WUBI_DICTIONARY)).unwrap());

    let newer = root.path().join("newer");
    fs::create_dir_all(&newer).unwrap();
    let newer = newer.join(assets::WUBI_DICTIONARY);
    sql(
        &newer,
        &format!(
            "CREATE TABLE wubi86{table}; CREATE TABLE wubi98{table}; CREATE TABLE wubixsj{table};
                 INSERT INTO wubixsj VALUES('ent','力',50);"
        ),
    );
    sql(
            &journal,
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted,updated_at) VALUES('pinyin','''ni','坏','upsert',5,0,2)",
        );
    assert!(merge_downloaded_wubi(&paths, &newer).is_err());
    assert!(!lacks_split_wubi_tables(&main, &newer).unwrap());
    assert_eq!(
        weight(&main, "SELECT weight FROM wubixsj WHERE value='力'"),
        Some(50)
    );

    sql(
        &journal,
        "DELETE FROM user_dictionary_operations WHERE dictionary='pinyin'",
    );
    assert!(merge_downloaded_wubi(&paths, &newer).unwrap());
    assert_eq!(
        weight(&main, "SELECT weight FROM wubixsj WHERE value='力'"),
        Some(77)
    );
    assert_eq!(
        weight(
            &main,
            &format!("SELECT count(*) FROM sqlite_master WHERE name='{WUBI_REPLAY_PENDING}'")
        ),
        Some(0)
    );
    assert!(!merge_downloaded_wubi(&paths, &newer).unwrap());
}

#[test]
fn weakly_canonical_resolves_the_existing_prefix() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().canonicalize().unwrap();
    assert_eq!(
        weakly_canonical(&root.path().join("a/./b/../c")).unwrap(),
        base.join("a/c")
    );
    assert_eq!(weakly_canonical(root.path()).unwrap(), base);
    assert!(roots_overlap(Path::new("/a/b"), Path::new("/a")));
    assert!(!roots_overlap(Path::new("/a/bc"), Path::new("/a/b")));
}

/// 发布的整套词库能完整准备：两个数据库复制进来（五笔码表并回主词库），两张 n-gram 表逐字节一致，每种日志行都回放到真实的表上。
#[test]
fn the_real_dictionary_set_stages_and_replays() {
    let Some(resources) = std::env::var_os("MSIME_EVAL_RESOURCES") else {
        eprintln!("skipped: MSIME_EVAL_RESOURCES is not set to the dict-v2.0.5 resource directory");
        return;
    };
    let resources = PathBuf::from(resources);
    let root = tempfile::tempdir().unwrap();
    let user = root.path().join("user");
    fs::create_dir_all(&user).unwrap();
    let journal = user.join(assets::USER_JOURNAL);
    sql(&journal, OPERATIONS_DDL);
    sql(
            &journal,
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,display,user_inserted) VALUES
               ('pinyin','ni''hao','拟好蒿','upsert',12345,'',1),
               ('pinyin','ni''hao''ni''hao''ni''hao''ni''hao','你好你好你好你好','upsert',7,'',1),
               ('wubi','wqvb','合成五笔','upsert',9,'',1),
               ('quick','zzfixture','合成短语','upsert',10,'',1),
               ('english','zzfixture','Zzfixture','upsert',11,'Zzfixture',1)",
        );
    let paths =
        prepare_runtime_paths(&resources, &user, &root.path().join("cache"), "real").unwrap();
    for name in [assets::BIGRAM_TABLE, assets::TRIGRAM_TABLE] {
        assert_eq!(
            fs::read(paths.dictionary(name)).unwrap(),
            fs::read(resources.join(name)).unwrap(),
            "{name}"
        );
    }
    let main = paths.dictionary(assets::MAIN_DICTIONARY);
    assert_eq!(
        weight(
            &main,
            "SELECT weight FROM tbl_2_n WHERE key='ni''hao' AND value='拟好蒿'"
        ),
        Some(12345)
    );
    assert_eq!(
        weight(
            &main,
            "SELECT weight FROM tbl_others_n WHERE value='你好你好你好你好'"
        ),
        Some(7)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi86 WHERE value='合成五笔'"),
        Some(9)
    );
    assert_eq!(
        weight(
            &main,
            "SELECT weight FROM quick_parases WHERE value='合成短语'"
        ),
        Some(10)
    );
    assert_eq!(
        weight(
            &paths.dictionary(assets::ENGLISH_DICTIONARY),
            "SELECT weight FROM english_words WHERE word='zzfixture' AND display='Zzfixture'"
        ),
        Some(11)
    );
    let shipped =
        |path: &Path| weight(path, "SELECT count(*) FROM tbl_2_n WHERE key='ni''hao'").unwrap();
    assert_eq!(
        shipped(&main),
        shipped(&resources.join(assets::MAIN_DICTIONARY)) + 1
    );
}

fn japanese_only() -> SchemeSet {
    SchemeSet::of(&[crate::types::SchemeType::JapaneseRomaji])
}

/// 只有日文（或越南文、藏文）的版本不带 `msime-pinyin.db`：代次只复制 `msime-english.db`，日志里的英文词照样回放，拼音行跳过而不拒绝这个代次；再次准备同一个代次也不要求 `msime-pinyin.db`。读 `msime-pinyin.db` 的集合缺了它仍然失败，与以前相同。
#[test]
fn a_generation_without_the_main_dictionary_holds_only_english() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    fs::remove_file(resources.join(assets::MAIN_DICTIONARY)).unwrap();
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let journal = user.join(assets::USER_JOURNAL);
    fs::create_dir_all(&user).unwrap();
    learn(&journal, "你", 1);
    sql(
            &journal,
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,display,user_inserted,updated_at) VALUES('english','zzfixture','Zzfixture','upsert',11,'Zzfixture',1,2)",
        );

    let paths =
        prepare_runtime_paths_for(&resources, &user, &cache, "v1", japanese_only()).unwrap();
    assert!(paths.dictionaries.join(assets::GENERATION_READY).is_file());
    assert!(!paths.dictionary(assets::MAIN_DICTIONARY).exists());
    assert!(!resources.join(assets::MAIN_DICTIONARY).exists());
    assert_eq!(
        weight(
            &paths.dictionary(assets::ENGLISH_DICTIONARY),
            "SELECT weight FROM english_words WHERE word='zzfixture' AND display='Zzfixture'"
        ),
        Some(11)
    );

    // 已经准备好的代次再准备一次：不要求 msime-pinyin.db，日志再回放一次。
    let again =
        prepare_runtime_paths_for(&resources, &user, &cache, "v1", japanese_only()).unwrap();
    assert_eq!(again, paths);
    assert!(!again.dictionary(assets::MAIN_DICTIONARY).exists());

    // 同一个资源目录给读 msime-pinyin.db 的集合准备，照旧因为缺 msime-pinyin.db 失败。
    let error = prepare_runtime_paths(&resources, &user, &cache, "v2").unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "{}{}",
            diagnostics::RUNTIME_COPY_FAILED,
            resources.join(assets::MAIN_DICTIONARY).display()
        )
    );
    assert!(!user.join("dictionaries/v2").exists());
    // 读 msime-pinyin.db 的集合也不接受一个没有 msime-pinyin.db 的现成代次。
    let error = prepare_runtime_paths(&resources, &user, &cache, "v1").unwrap_err();
    assert_eq!(
        error.to_string(),
        diagnostics::INCOMPLETE_RUNTIME_GENERATION
    );
}

/// 不要求 `msime-english.db` 的集合（不含全拼、双拼、五笔）在资源目录没带它时，代次里两个库都没有，日志一行也不回放、原样留着；就绪的代次再准备也不要求它，后来才放进资源目录的英文库不改变这个代次。中文集合缺了英文库仍然失败，不留下暂存目录。
#[test]
fn english_follows_the_scheme_set() {
    let root = tempfile::tempdir().unwrap();
    let empty = root.path().join("empty-resources");
    fs::create_dir_all(&empty).unwrap();
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let journal = user.join(assets::USER_JOURNAL);
    fs::create_dir_all(&user).unwrap();
    learn(&journal, "你", 1);
    sql(
            &journal,
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,display,user_inserted,updated_at) VALUES('english','zzfixture','Zzfixture','upsert',11,'Zzfixture',1,2)",
        );

    let paths = prepare_runtime_paths_for(&empty, &user, &cache, "v1", japanese_only()).unwrap();
    assert!(paths.dictionaries.join(assets::GENERATION_READY).is_file());
    assert!(!paths.dictionary(assets::MAIN_DICTIONARY).exists());
    assert!(!paths.dictionary(assets::ENGLISH_DICTIONARY).exists());
    assert_eq!(
        weight(
            &journal,
            "SELECT weight FROM user_dictionary_operations WHERE key='zzfixture'"
        ),
        Some(11)
    );
    let full = resources(root.path());
    fs::copy(
        full.join(assets::ENGLISH_DICTIONARY),
        empty.join(assets::ENGLISH_DICTIONARY),
    )
    .unwrap();
    let again = prepare_runtime_paths_for(&empty, &user, &cache, "v1", japanese_only()).unwrap();
    assert_eq!(again, paths);
    assert!(!again.dictionary(assets::ENGLISH_DICTIONARY).exists());
    // 换一个代次 id 才会把新放进来的英文库复制进去，日志里的英文词也回放进去。
    let shipped = prepare_runtime_paths_for(&empty, &user, &cache, "v2", japanese_only()).unwrap();
    assert_eq!(
        weight(
            &shipped.dictionary(assets::ENGLISH_DICTIONARY),
            "SELECT weight FROM english_words WHERE word='zzfixture' AND display='Zzfixture'"
        ),
        Some(11)
    );

    let chinese = root.path().join("chinese-resources");
    fs::create_dir_all(&chinese).unwrap();
    fs::copy(
        full.join(assets::MAIN_DICTIONARY),
        chinese.join(assets::MAIN_DICTIONARY),
    )
    .unwrap();
    let error = prepare_runtime_paths(&chinese, &user, &cache, "v3").unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "{}{}",
            diagnostics::RUNTIME_COPY_FAILED,
            chinese.join(assets::ENGLISH_DICTIONARY).display()
        )
    );
    assert!(stages(&user).is_empty());
    assert!(!user.join("dictionaries/v3").exists());
    // 读主库的集合也不接受一个没有英文库的现成代次。
    let error = prepare_runtime_paths(&empty, &user, &cache, "v1").unwrap_err();
    assert_eq!(
        error.to_string(),
        diagnostics::INCOMPLETE_RUNTIME_GENERATION
    );
}

#[cfg(unix)]
#[test]
fn generation_copy_rejects_a_symlinked_source() {
    use std::os::unix::fs::symlink;

    let directory = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let source = outside.path().join("source.bin");
    let target = directory.path().join("target.bin");
    std::fs::write(&source, b"outside").unwrap();
    symlink(&source, directory.path().join("linked.bin")).unwrap();

    assert!(copy_private_file(&directory.path().join("linked.bin"), &target).is_err());
    assert!(!target.exists());
}

#[cfg(unix)]
#[test]
fn generation_marker_writing_rejects_a_symlink() {
    use std::os::unix::fs::symlink;

    let directory = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("outside.txt");
    std::fs::write(&target, b"keep").unwrap();
    let marker = directory.path().join(".ready");
    symlink(&target, &marker).unwrap();

    assert!(write_private_file(&marker, b"ready\n").is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"keep");
}

fn stamp(path: &Path, version: i32) {
    sql(
        path,
        &format!(
            "{} INSERT OR REPLACE INTO metadata VALUES('format_version', '{version}');",
            crate::format::METADATA_SCHEMA
        ),
    );
}

fn assert_unsupported(error: &EngineError, file: &str) {
    let text = error.to_string();
    assert!(
        text.starts_with(diagnostics::DICTIONARY_FORMAT_UNSUPPORTED),
        "{text}"
    );
    assert!(text.contains(file), "{text}");
}

/// 带文件内版本的主库照常准备，`metadata` 随备份一起进代次；比引擎新的主库拒绝准备，不留下代次也不留下暂存目录。没有 `metadata` 的旧发布由其余测试覆盖。
#[test]
fn preparation_checks_the_main_dictionary_format_version() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let main = resources.join(assets::MAIN_DICTIONARY);

    stamp(&main, crate::format::FORMAT_VERSION);
    let prepared = prepare_runtime_paths(&resources, &user, &cache, "current").unwrap();
    let copy = Connection::open(prepared.dictionary(assets::MAIN_DICTIONARY)).unwrap();
    assert_eq!(
        crate::format::check_format_version(&copy, assets::MAIN_DICTIONARY).unwrap(),
        crate::format::FORMAT_VERSION
    );

    stamp(&main, crate::format::FORMAT_VERSION + 1);
    let error = prepare_runtime_paths(&resources, &user, &cache, "newer").unwrap_err();
    assert_unsupported(&error, assets::MAIN_DICTIONARY);
    assert!(!user.join("dictionaries").join("newer").exists());
    assert!(stages(&user).is_empty());
}

/// 已经就绪的代次再次打开时也查主库副本：更新的引擎用更新格式准备好的代次，降级后的引擎不能照旧格式去读。
#[test]
fn reopening_a_ready_generation_checks_the_main_dictionary_format_version() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let prepared = prepare_runtime_paths(&resources, &user, &cache, "current").unwrap();
    let copy = prepared.dictionary(assets::MAIN_DICTIONARY);
    assert!(prepared
        .dictionaries
        .join(assets::GENERATION_READY)
        .is_file());

    stamp(&copy, crate::format::FORMAT_VERSION);
    prepare_runtime_paths(&resources, &user, &cache, "current").unwrap();

    stamp(&copy, crate::format::FORMAT_VERSION + 1);
    let error = prepare_runtime_paths(&resources, &user, &cache, "current").unwrap_err();
    assert_unsupported(&error, assets::MAIN_DICTIONARY);
}

/// 单独发布的五笔库同样检查：比引擎新的 `msime-wubi.db` 不会并进代次。
#[test]
fn preparation_checks_the_wubi_dictionary_format_version() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let user = root.path().join("user");
    let cache = root.path().join("cache");
    let wubi = resources.join(assets::WUBI_DICTIONARY);
    sql(
            &wubi,
            "CREATE TABLE wubi86(key TEXT NOT NULL,value TEXT NOT NULL,weight INTEGER NOT NULL DEFAULT 0,UNIQUE(key,value));
             INSERT INTO wubi86 VALUES('wq','你',10);",
        );
    stamp(&wubi, crate::format::FORMAT_VERSION + 1);
    let error = prepare_runtime_paths(&resources, &user, &cache, "newer").unwrap_err();
    assert_unsupported(&error, assets::WUBI_DICTIONARY);
    assert!(!user.join("dictionaries").join("newer").exists());

    stamp(&wubi, crate::format::FORMAT_VERSION);
    let prepared = prepare_runtime_paths(&resources, &user, &cache, "current").unwrap();
    assert_eq!(
        weight(
            &prepared.dictionary(assets::MAIN_DICTIONARY),
            "SELECT weight FROM wubi86 WHERE value='你'"
        ),
        Some(10)
    );
}

/// 只读布局在建会话时检查；其他布局不在这里查。
#[test]
fn the_read_only_layout_checks_the_format_version() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let paths = RuntimePaths {
        resources: resources.clone(),
        user_data: root.path().join("user"),
        cache: root.path().join("cache"),
        dictionaries: resources.clone(),
    };
    check_read_only_layout(&paths).unwrap();
    stamp(
        &resources.join(assets::MAIN_DICTIONARY),
        crate::format::FORMAT_VERSION + 1,
    );
    let error = check_read_only_layout(&paths).unwrap_err();
    assert_unsupported(&error, assets::MAIN_DICTIONARY);
    let error = crate::Session::new(crate::SessionOptions::new(paths.clone()))
        .err()
        .expect("a newer dictionary format refuses the session");
    assert_unsupported(&error, assets::MAIN_DICTIONARY);
    let generation = RuntimePaths {
        dictionaries: root.path().join("user/dictionaries/v1"),
        ..paths
    };
    check_read_only_layout(&generation).unwrap();
}

#[test]
fn deferred_wubi_preparation_skips_merge_until_activated_then_replays_and_indexes() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let wubi = resources.join(assets::WUBI_DICTIONARY);
    sql(
            &wubi,
            "CREATE TABLE wubi86(\"key\" TEXT NOT NULL,\"value\" TEXT NOT NULL,\"weight\" INTEGER NOT NULL DEFAULT 0,UNIQUE(\"key\",\"value\"));
             CREATE INDEX idx_wubi86_key_weight ON wubi86(\"key\",\"weight\" DESC);
             INSERT INTO wubi86(rowid,\"key\",\"value\",weight) VALUES(7,'aaaa','工',90),(9,'wqvb','你好',100);",
        );
    let user = root.path().join("user");
    fs::create_dir_all(&user).unwrap();
    let journal = user.join(assets::USER_JOURNAL);
    sql(&journal, OPERATIONS_DDL);
    sql(
            &journal,
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted,updated_at) VALUES
               ('wubi','wqvb','你好', 'upsert', 555, 0, 1)",
        );
    let cache = root.path().join("cache");

    let paths = prepare_runtime_paths_deferred_wubi(
        &resources,
        &user,
        &cache,
        "deferred-v1",
        SchemeSet::ALL,
    )
    .unwrap();
    let main = paths.dictionary(assets::MAIN_DICTIONARY);
    assert_eq!(
        weight(
            &main,
            "SELECT count(*) FROM sqlite_master WHERE name='wubi86'"
        ),
        Some(0),
        "cold deferred generation must not eagerly merge wubi86"
    );

    let reopened = prepare_runtime_paths_deferred_wubi(
        &resources,
        &user,
        &cache,
        "deferred-v1",
        SchemeSet::ALL,
    )
    .unwrap();
    assert_eq!(reopened, paths);
    assert_eq!(
        weight(
            &main,
            "SELECT count(*) FROM sqlite_master WHERE name='wubi86'"
        ),
        Some(0),
        "warm deferred reopen must not eagerly merge wubi86"
    );

    assert!(ensure_wubi_merged(&paths, &wubi).unwrap());
    assert_eq!(
        weight(&main, "SELECT rowid FROM wubi86 WHERE value='工'"),
        Some(7)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi86 WHERE value='你好'"),
        Some(555)
    );
    assert_eq!(reverse_indexes(&main), ["idx_wubi86_value"]);
    assert!(!ensure_wubi_merged(&paths, &wubi).unwrap());
}

#[test]
fn truncated_sqlite_source_is_rejected_by_prepare_runtime_paths() {
    for payload in [b"SQLite format 3\0".as_slice(), &[b'S'; 100]] {
        let root = tempfile::tempdir().unwrap();
        let res = root.path().join("resources");
        fs::create_dir_all(&res).unwrap();
        fs::write(res.join(assets::MAIN_DICTIONARY), payload).unwrap();
        fs::write(res.join(assets::ENGLISH_DICTIONARY), payload).unwrap();
        let err = prepare_runtime_paths(
            &res,
            &root.path().join("user"),
            &root.path().join("cache"),
            "truncated-v1",
        )
        .unwrap_err();
        assert!(
            err.to_string().contains(diagnostics::RUNTIME_COPY_FAILED),
            "unexpected error: {err}"
        );
        assert!(!root
            .path()
            .join("user/dictionaries/truncated-v1")
            .join(assets::GENERATION_READY)
            .exists());
    }
}

#[cfg(unix)]
#[test]
fn cloned_databases_strip_group_world_write_bits() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let res = resources(root.path());
    for name in [assets::MAIN_DICTIONARY, assets::ENGLISH_DICTIONARY] {
        fs::set_permissions(res.join(name), fs::Permissions::from_mode(0o666)).unwrap();
    }
    let paths = prepare_runtime_paths(
        &res,
        &root.path().join("user"),
        &root.path().join("cache"),
        "perms-v1",
    )
    .unwrap();
    for name in [assets::MAIN_DICTIONARY, assets::ENGLISH_DICTIONARY] {
        let mode = fs::metadata(paths.dictionary(name))
            .unwrap()
            .permissions()
            .mode()
            & 0o7777;
        assert_eq!(mode & 0o022, 0, "group/world write bits leaked: {mode:o}");
        assert_eq!(mode & 0o600, 0o600, "owner rw missing: {mode:o}");
    }
    let copied = root.path().join("copied-private.db");
    copy_private_file(&res.join(assets::MAIN_DICTIONARY), &copied).unwrap();
    let private_mode = fs::metadata(&copied).unwrap().permissions().mode() & 0o7777;
    assert_eq!(
        private_mode & 0o022,
        0,
        "copy_private_file leaked group/world write bits: {private_mode:o}"
    );
}
