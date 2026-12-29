use super::*;

#[test]
fn validates_and_normalizes_personal_dictionary_entries() {
    let normalized = dictionary_validate(&DictionaryEntry {
        kind: DictionaryKind::Pinyin,
        key: "NI HAO".into(),
        value: "拟好".into(),
        weight: 100_000,
    })
    .unwrap();
    assert_eq!(normalized.key, "ni'hao");
    let english = dictionary_validate(&DictionaryEntry {
        kind: DictionaryKind::English,
        key: "dont".into(),
        value: "don't".into(),
        weight: 100_000,
    })
    .unwrap();
    assert_eq!(english.key, "dont");
    assert_eq!(english.value, "don't");
    assert!(dictionary_validate(&DictionaryEntry {
        kind: DictionaryKind::English,
        key: "wrong_code".into(),
        value: "Word".into(),
        weight: 100_000,
    })
    .is_err());
}

#[test]
fn learned_glosses_survive_unavailable_packaged_dictionary() {
    let resources = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let resources_path = resources.path().to_str().unwrap();
    let user_path = user.path().to_str().unwrap();
    let candidates = vec![
        ("测试".into(), 0),
        ("Synthetic".into(), 4),
        ("Missing".into(), 4),
    ];
    let error = candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap_err();
    assert_eq!(error.to_string(), "Candidate gloss dictionary unavailable");
    assert!(save_candidate_gloss(
        user_path,
        true,
        "测试",
        "synthetic gloss"
    ));
    assert!(save_candidate_gloss(
        user_path,
        false,
        "synthetic",
        "合成释义"
    ));
    let expected = vec![
        "synthetic gloss".to_owned(),
        "合成释义".to_owned(),
        String::new(),
    ];
    assert_eq!(
        candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap(),
        expected
    );
    let packaged = resources.path().join("msime-english.db");
    std::fs::write(&packaged, "synthetic damaged database").unwrap();
    assert_eq!(
        candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap(),
        expected
    );
    assert!(candidate_glosses(resources_path, &candidates).is_err());
    std::fs::remove_file(&packaged).unwrap();
    Connection::open(&packaged)
        .unwrap()
        .execute_batch(&format!(
            "{ENGLISH_SCHEMA}
            INSERT INTO en_zh_glosses VALUES('missing','发布释义');
            INSERT INTO zh_en_glosses VALUES('测试','packaged gloss');"
        ))
        .unwrap();
    assert_eq!(
        candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap(),
        vec!["synthetic gloss", "合成释义", "发布释义"]
    );
    std::fs::write(
        user.path().join("translation-glosses.db"),
        "synthetic damaged database",
    )
    .unwrap();
    assert_eq!(
        candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap(),
        vec!["packaged gloss", "", "发布释义"]
    );
}

// The user's own file wins through an emergent route: translation-glosses.db sits in the directory the settings page writes custom_translations.txt to, and the learned store reads its sidecar from beside itself. Moving either file, or giving the learned store an explicit translations path, would silently drop the user's glosses to the bottom; this test is what would notice.
#[test]
fn hand_written_glosses_outrank_learned_and_packaged_ones() {
    let resources = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    Connection::open(resources.path().join("msime-english.db"))
        .unwrap()
        .execute_batch(&format!(
            "{ENGLISH_SCHEMA} INSERT INTO zh_en_glosses VALUES('测试','packaged gloss');"
        ))
        .unwrap();
    let resources_path = resources.path().to_str().unwrap();
    let user_path = user.path().to_str().unwrap();
    let candidates = vec![("测试".into(), 0)];

    assert_eq!(
        candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap(),
        vec!["packaged gloss"]
    );
    assert!(save_candidate_gloss(
        user_path,
        true,
        "测试",
        "learned gloss"
    ));
    assert_eq!(
        candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap(),
        vec!["learned gloss"]
    );
    std::fs::write(
        user.path().join("custom_translations.txt"),
        "测试\thand written gloss\n",
    )
    .unwrap();
    assert_eq!(
        candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap(),
        vec!["hand written gloss"]
    );
}

/// The user's own `custom_translations.txt` outranks every automatic gloss even before any online gloss was saved, which is when `translation-glosses.db` first appears; the file Settings writes must not wait for that store.
#[test]
fn hand_written_glosses_apply_without_a_learned_store() {
    let resources = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    Connection::open(resources.path().join("msime-english.db"))
        .unwrap()
        .execute_batch(&format!(
            "{ENGLISH_SCHEMA} INSERT INTO zh_en_glosses VALUES('测试','packaged gloss');
             INSERT INTO en_zh_glosses VALUES('hello','打招呼');"
        ))
        .unwrap();
    std::fs::write(
        user.path().join("custom_translations.txt"),
        "测试\thand written gloss\nhello\t你好\n",
    )
    .unwrap();
    let resources_path = resources.path().to_str().unwrap();
    let user_path = user.path().to_str().unwrap();
    let candidates = vec![("测试".into(), 0), ("hello".into(), 4)];
    assert!(!user.path().join("translation-glosses.db").exists());
    assert_eq!(
        candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap(),
        vec!["hand written gloss", "你好"]
    );
    // The macOS learned-gloss path asks for the user overlay alone.
    assert_eq!(
        candidate_glosses_with_user("", user_path, &candidates).unwrap(),
        vec!["hand written gloss", "你好"]
    );
    assert!(!user.path().join("translation-glosses.db").exists());
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        candidate_glosses_with_user("", empty.path().to_str().unwrap(), &candidates)
            .unwrap_err()
            .to_string(),
        crate::diagnostics::CANDIDATE_GLOSS_UNAVAILABLE
    );
}

/// 释义来源在查询线程里按路径加文件身份缓存，省掉每个按键重新打开词库；同一线程上改写自定义译文、删掉学到的释义库、换掉发布词库，下一次查询都要看到新文件，结果与每次重新打开相同。替换的文件都比原来长，免得粗粒度的修改时间和复用的 inode 让新旧文件看起来一样。
#[test]
fn cached_glosses_follow_replaced_and_removed_files() {
    let resources = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let packaged = resources.path().join("msime-english.db");
    Connection::open(&packaged)
        .unwrap()
        .execute_batch(&format!(
            "{ENGLISH_SCHEMA} INSERT INTO zh_en_glosses VALUES('测试','packaged gloss');"
        ))
        .unwrap();
    let resources_path = resources.path().to_str().unwrap();
    let user_path = user.path().to_str().unwrap();
    let candidates = vec![("测试".into(), 0)];
    let glosses = || candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap();
    assert_eq!(glosses(), vec!["packaged gloss"]);
    assert_eq!(glosses(), vec!["packaged gloss"]);

    let custom = user.path().join("custom_translations.txt");
    std::fs::write(&custom, "测试\thand written gloss\n").unwrap();
    assert_eq!(glosses(), vec!["hand written gloss"]);
    std::fs::write(
        &custom,
        "# edited in Settings\n测试\tedited hand written gloss\n",
    )
    .unwrap();
    assert_eq!(glosses(), vec!["edited hand written gloss"]);
    std::fs::remove_file(&custom).unwrap();
    assert_eq!(glosses(), vec!["packaged gloss"]);

    assert!(save_candidate_gloss(
        user_path,
        true,
        "测试",
        "learned gloss"
    ));
    assert_eq!(glosses(), vec!["learned gloss"]);
    assert!(save_candidate_gloss(
        user_path,
        true,
        "测试",
        "relearned gloss"
    ));
    assert_eq!(glosses(), vec!["relearned gloss"]);
    std::fs::remove_file(user.path().join("translation-glosses.db")).unwrap();
    assert_eq!(glosses(), vec!["packaged gloss"]);

    std::fs::remove_file(&packaged).unwrap();
    Connection::open(&packaged)
        .unwrap()
        .execute_batch(&format!(
            "{ENGLISH_SCHEMA} INSERT INTO zh_en_glosses VALUES('测试','replaced gloss');
             CREATE TABLE padding(value BLOB); INSERT INTO padding VALUES(zeroblob(65536));"
        ))
        .unwrap();
    assert_eq!(glosses(), vec!["replaced gloss"]);
    assert_eq!(
        candidate_glosses(resources_path, &candidates).unwrap(),
        vec!["replaced gloss"]
    );
    std::fs::remove_file(&packaged).unwrap();
    assert!(candidate_glosses(resources_path, &candidates).is_err());
}

/// 离线释义库的连接同样按文件身份缓存：换成另一种语言的文件、再删掉，下一次查询给出和重新打开一样的结果。
#[test]
fn cached_offline_target_glosses_follow_replaced_and_removed_files() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("zh-fr.db");
    offline_gloss_database(&path, "fr", 1);
    let candidates = vec![("猫".into(), 0)];
    let glosses = || candidate_target_glosses(path.to_str().unwrap(), "fr", &candidates);
    assert_eq!(glosses().unwrap(), vec!["chat, chatte; félin"]);
    assert_eq!(glosses().unwrap(), vec!["chat, chatte; félin"]);

    std::fs::remove_file(&path).unwrap();
    offline_gloss_database(&path, "ja", 1);
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE padding(value BLOB); INSERT INTO padding VALUES(zeroblob(65536));",
        )
        .unwrap();
    assert_eq!(
        glosses().unwrap_err().to_string(),
        "Offline gloss dictionary language mismatch"
    );
    assert_eq!(
        candidate_target_glosses(path.to_str().unwrap(), "ja", &candidates).unwrap(),
        vec!["chat, chatte; félin"]
    );

    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        glosses().unwrap_err().to_string(),
        "Offline gloss dictionary unavailable"
    );
    assert!(!path.exists(), "a read-only open must not create the file");
}

/// 键盘收起、内存吃紧时宿主释放调用线程的释义缓存；之后的查询重新打开词库、重新读自定义译文，结果与释放前相同，没打开过任何缓存时释放也不出错。
#[test]
fn released_gloss_caches_reopen_on_the_next_query() {
    release_gloss_caches();
    let resources = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    Connection::open(resources.path().join("msime-english.db"))
        .unwrap()
        .execute_batch(&format!(
            "{ENGLISH_SCHEMA} INSERT INTO zh_en_glosses VALUES('测试','packaged gloss');"
        ))
        .unwrap();
    std::fs::write(
        user.path().join("custom_translations.txt"),
        "你好\thand written gloss\n",
    )
    .unwrap();
    let target = resources.path().join("zh-fr.db");
    offline_gloss_database(&target, "fr", 1);
    let resources_path = resources.path().to_str().unwrap();
    let user_path = user.path().to_str().unwrap();
    let candidates = vec![("测试".into(), 0), ("你好".into(), 0)];
    let glosses = || candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap();
    let target_candidates = vec![("猫".into(), 0)];
    let target_glosses =
        || candidate_target_glosses(target.to_str().unwrap(), "fr", &target_candidates).unwrap();
    assert_eq!(glosses(), vec!["packaged gloss", "hand written gloss"]);
    assert_eq!(target_glosses(), vec!["chat, chatte; félin"]);

    release_gloss_caches();
    assert_eq!(glosses(), vec!["packaged gloss", "hand written gloss"]);
    assert_eq!(target_glosses(), vec!["chat, chatte; félin"]);
}

#[cfg(unix)]
#[test]
fn learned_glosses_reject_a_symlinked_database() {
    use std::os::unix::fs::symlink;

    let resources = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let external = tempfile::tempdir().unwrap();
    Connection::open(resources.path().join("msime-english.db"))
        .unwrap()
        .execute_batch(&format!(
            "{ENGLISH_SCHEMA} INSERT INTO zh_en_glosses VALUES('测试','packaged gloss');"
        ))
        .unwrap();
    assert!(save_candidate_gloss(
        external.path().to_str().unwrap(),
        true,
        "测试",
        "external gloss",
    ));
    symlink(
        external.path().join("translation-glosses.db"),
        user.path().join("translation-glosses.db"),
    )
    .unwrap();

    let candidates = vec![("测试".into(), 0)];
    assert_eq!(
        candidate_glosses_with_user(
            resources.path().to_str().unwrap(),
            user.path().to_str().unwrap(),
            &candidates,
        )
        .unwrap(),
        vec!["packaged gloss"]
    );
}

#[cfg(unix)]
#[test]
fn saving_learned_glosses_rejects_a_symlinked_database() {
    use std::os::unix::fs::symlink;

    let user = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let external = outside.path().join("external.db");
    symlink(&external, user.path().join("translation-glosses.db")).unwrap();

    assert!(!save_candidate_gloss(
        user.path().to_str().unwrap(),
        true,
        "测试",
        "external gloss",
    ));
    assert!(!external.exists());
}

#[test]
fn unsafe_learned_glosses_fall_back_to_packaged_values() {
    let resources = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    Connection::open(resources.path().join("msime-english.db"))
        .unwrap()
        .execute_batch(&format!(
            "{ENGLISH_SCHEMA} INSERT INTO zh_en_glosses VALUES('测试','packaged gloss');"
        ))
        .unwrap();
    let resources_path = resources.path().to_str().unwrap();
    let user_path = user.path().to_str().unwrap();
    let candidates = vec![("测试".into(), 0)];

    for codepoint in (1..=0x1f).chain(0x7f..=0x9f) {
        let control = char::from_u32(codepoint).unwrap();
        if matches!(control, '\t' | '\n' | '\r') {
            continue;
        }
        assert!(save_candidate_gloss(
            user_path,
            true,
            "测试",
            &format!("before{control}after"),
        ));
        assert_eq!(
            candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap(),
            vec!["packaged gloss"]
        );
    }
    for whitespace in ['\t', '\n', '\r'] {
        assert!(save_candidate_gloss(
            user_path,
            true,
            "测试",
            &format!("learned{whitespace}gloss"),
        ));
        assert_eq!(
            candidate_glosses_with_user(resources_path, user_path, &candidates).unwrap(),
            vec!["learned gloss"]
        );
    }
}

#[test]
fn target_phonetics_read_their_own_language_table_only() {
    let directory = tempfile::tempdir().unwrap();
    let french = directory.path().join("fr-phonetic.db");
    Connection::open(&french)
        .unwrap()
        .execute_batch(
            "CREATE TABLE fr_phonetics(word TEXT PRIMARY KEY, phonetic TEXT NOT NULL) WITHOUT ROWID;
             CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
             INSERT INTO meta VALUES('kind', 'fr_phonetic');
             INSERT INTO fr_phonetics VALUES('chat', '/ʃa/');
             INSERT INTO fr_phonetics VALUES('pomme de terre', '/pɔm də tɛʁ/');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    let path = french.to_str().unwrap();
    let words = vec![
        "pomme de terre".to_owned(),
        "chien".to_owned(),
        "chat".to_owned(),
    ];
    assert_eq!(
        phonetics(path, "fr", &words).unwrap(),
        vec!["/pɔm də tɛʁ/", "", "/ʃa/"]
    );
    // 法语表被当成西语或英文表来查时拒绝，而不是照读。
    assert!(phonetics(path, "es", &words).is_err());
    assert!(english_phonetics(path, &words).is_err());
    // 表名由语言拼出，所以只接受已知的语言代码。
    assert!(phonetics(path, "fr_phonetics; --", &words).is_err());
    assert!(phonetics(path, "", &words).is_err());
}

#[cfg(unix)]
#[test]
fn english_phonetics_rejects_a_linked_database() {
    use std::os::unix::fs::symlink;

    let directory = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let external = outside.path().join("en-phonetic.db");
    pronunciation_database(&external, "en_phonetic", 1);
    let linked = directory.path().join("en-phonetic.db");
    symlink(&external, &linked).unwrap();

    assert!(english_phonetics(linked.to_str().unwrap(), &["love".to_owned()]).is_err());
}

#[cfg(any(unix, windows))]
#[test]
fn english_phonetics_rejects_a_hard_linked_database() {
    let directory = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let external = outside.path().join("en-phonetic.db");
    pronunciation_database(&external, "en_phonetic", 1);
    let linked = directory.path().join("en-phonetic.db");
    std::fs::hard_link(&external, &linked).unwrap();
    // 别的用户也能写的目录里，多链接文件可能是他们放的；Windows 上多链接一律拒绝。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
    }

    assert!(english_phonetics(linked.to_str().unwrap(), &["love".to_owned()]).is_err());
}

/// 发音库是只读的随包资源；Nix 的 store 去重把它合并成硬链接后，所在目录只有属主能写，照常查询（#6386）。
#[cfg(unix)]
#[test]
fn english_phonetics_reads_a_hard_linked_database_in_a_closed_directory() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    // 只有属主能写；临时目录的权限取决于 umask。
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let original = directory.path().join("en-phonetic.db");
    pronunciation_database(&original, "en_phonetic", 1);
    std::fs::hard_link(&original, directory.path().join("deduplicated.db")).unwrap();

    assert!(english_phonetics(original.to_str().unwrap(), &["love".to_owned()]).is_ok());
}

#[test]
fn reset_learned_data_restores_packaged_dictionaries_and_clears_journal() {
    // Both an ASCII root and one carrying Chinese characters: the reset derives temporary, backup and SQLite sidecar names from these paths, and on Windows a narrow conversion of the second either mangles it or throws after files are already published.
    for component in ["ascii", "陆傲天"] {
        reset_learned_data_under_root(component);
    }
}

#[test]
fn reset_refuses_to_reset_the_packaged_bundle_in_place() {
    let root = tempfile::tempdir().unwrap();
    let mut value = options(root.path());
    value.dictionaries = value.resources.clone();
    assert_eq!(
        reset_learned_data(&value).unwrap_err().to_string(),
        "Cannot reset packaged dictionaries in place"
    );
    let value = options(root.path());
    assert_eq!(
        reset_learned_data(&value).unwrap_err().to_string(),
        "Packaged dictionary is unavailable"
    );
}

#[test]
fn dictionary_revision_uses_real_journal_and_rejects_corruption() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let before = dictionary_state_revision(&value).unwrap();
    assert_eq!(before.len(), 64);
    assert_eq!(before, dictionary_state_revision(&value).unwrap());
    let journal = Path::new(&value.user_data).join("msime_user.db");
    assert!(!journal.exists());
    std::fs::write(&journal, b"synthetic invalid database").unwrap();
    assert!(dictionary_state_revision(&value).is_err());
    assert_eq!(
        std::fs::read(&journal).unwrap(),
        b"synthetic invalid database"
    );
}

#[test]
fn custom_helpcode_table_is_loaded_by_the_engine_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    let custom = Path::new(&value.resources).join("helpcodes").join("custom");
    std::fs::create_dir_all(&custom).unwrap();
    std::fs::write(
        custom.join("synthetic.txt"),
        "\u{feff}# name: Synthetic\r\n# name_en: Synthetic\r\n你=ab\r\n",
    )
    .unwrap();
    value.helpcode = true;
    value.helpcode_schema = "custom/synthetic".into();

    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"ni");
    assert!(session.character(b'A', true).unwrap().handled);
}

/// 辅助码表插件坏掉后宿主用 `None` 退回方案原来的表；那张表是已被删掉的 `custom/<stem>` 时装上空表，不让宿主的每次聚焦都失败。
#[test]
fn a_missing_fallback_schema_gives_an_empty_helpcode_table() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    let custom = Path::new(&value.resources).join("helpcodes").join("custom");
    std::fs::create_dir_all(&custom).unwrap();
    std::fs::write(custom.join("synthetic.txt"), "你=ab\n").unwrap();
    value.helpcode = true;
    value.helpcode_schema = "custom/synthetic".into();
    value.helpcode_table = Some(std::sync::Arc::new(HelpcodeKeymap::from_codes(
        [("你".to_owned(), "cd".to_owned())].into_iter().collect(),
    )));
    let mut session = Session::new(&value).unwrap();
    std::fs::remove_file(custom.join("synthetic.txt")).unwrap();

    session
        .set_helpcode_table(None)
        .expect("a missing fallback schema failed the replacement");
    type_text(&mut session, b"ni");
    let view = session.snapshot().unwrap();
    assert!(
        view.candidate_annotations.iter().all(String::is_empty),
        "{:?}",
        view.candidate_annotations
    );
    // 回退仍然缺失时再换一次也一样。
    session.set_helpcode_table(None).unwrap();
}

/// The jiajia table this repository carries is injected rather than shipped inside a locked archive, so it is the one that can go missing, be truncated by a bad merge or be saved in an encoding the engine reads as nothing. An entry the parser rejects is silently absent at runtime, which is why this loads it through the engine's own loader and counts.
#[test]
#[ignore = "Optional upstream helpcode table is not redistributed by Owl"]
fn the_carried_jiajia_table_parses_the_way_the_engine_reads_it() {
    let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources");
    let text = std::fs::read_to_string(resources.join("helpcodes/jiajia_helpcode.txt")).unwrap();
    let keymap = crate::helpcode::load_helpcode_keymap(&resources, "jiajia").unwrap();
    // Codes quoted in resources/helpcodes/NOTICE.md as coming from the alignment.
    for (character, code) in [("好", "nz"), ("你", "de"), ("中", "ks"), ("国", "ky")] {
        assert_eq!(keymap.code(character), Some(code));
    }
    // 来源声明记录 21327 条，每行一条；解析器漏掉任何一行都会使总数不足。
    assert_eq!(keymap.len(), 21327);
    assert_eq!(text.lines().filter(|line| !line.is_empty()).count(), 21327);
}

#[test]
fn microsoft_profile_accepts_semicolon_as_an_ing_final() {
    let dir = tempfile::tempdir().unwrap();
    for profile in 0..4 {
        let mut options = options(dir.path());
        options.scheme = 1;
        options.shuangpin_profile = profile;
        let mut session = Session::new(&options).unwrap();
        type_text(&mut session, b"b;");
        let snapshot = session.snapshot().unwrap();
        assert_eq!(snapshot.editing_text, if profile == 3 { "b;" } else { "b" });
        assert_eq!(snapshot.microsoft_shuangpin, profile == 3);
    }
}

#[test]
fn custom_profile_runs_the_users_table() {
    let dir = tempfile::tempdir().unwrap();
    let mut options = options(dir.path());
    options.scheme = 1;
    options.shuangpin_profile = 4;
    options.shuangpin_custom_profile = Some(custom_table());
    options.shuangpin_preedit_uses_raw = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"ahx;oa");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.shuangpin_profile, "custom");
    // `;` 上有韵母，宿主要把它当字母键送进来。
    assert!(snapshot.microsoft_shuangpin);
    assert_eq!(snapshot.editing_text, "ahx;oa");
    assert_eq!(snapshot.segment_raw_boundaries, vec![0, 2, 4, 6]);
    assert_eq!(snapshot.preedit, "zhang'xing'a");
    // 偶数位置上的 `;` 不是一个音节的第二个键，不收。
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"ah;");
    assert_eq!(session.snapshot().unwrap().editing_text, "ah");
}

/// 韵母都不在 `;` 上、只有零声母编码用 `;` 做第二个键时，会话照样收 `;`，并告诉宿主把它当字母键送进来。
#[test]
fn custom_profile_accepts_semicolon_used_only_by_a_zero_initial_code() {
    let dir = tempfile::tempdir().unwrap();
    let mut table = custom_table();
    for (unit, key) in &mut table.finals {
        if unit == "ing" {
            *key = "k".to_owned();
        }
    }
    for (unit, key) in &mut table.zero_initials {
        if unit == "a" {
            *key = "o;".to_owned();
        }
    }
    let mut options = options(dir.path());
    options.scheme = 1;
    options.shuangpin_profile = 4;
    options.shuangpin_custom_profile = Some(table);
    options.shuangpin_preedit_uses_raw = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"xko;");
    let snapshot = session.snapshot().unwrap();
    assert!(snapshot.microsoft_shuangpin);
    assert_eq!(snapshot.editing_text, "xko;");
    assert_eq!(snapshot.preedit, "xing'a");
}

#[test]
fn custom_profile_needs_a_valid_table_only_when_shuangpin_is_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let mut options = options(dir.path());
    options.shuangpin_profile = 4;
    let message = |value: &EngineOptions| Session::new(value).err().unwrap().to_string();
    assert_eq!(
        message(&options),
        "Invalid custom shuangpin profile: no table"
    );
    let mut table = custom_table();
    table.finals.retain(|(unit, _)| unit != "iong");
    options.shuangpin_custom_profile = Some(table);
    assert_eq!(
        message(&options),
        "Invalid custom shuangpin profile: finals unit \"iong\" has no key"
    );
    // 没有双拼的会话用不上这份设置，按小鹤建起来。
    options.enabled_schemes = crate::types::SchemeSet::of(&[crate::types::SchemeType::Quanpin]);
    let session = Session::new(&options).unwrap();
    assert_eq!(session.snapshot().unwrap().shuangpin_profile, "xiaohe");
}

#[test]
fn microsoft_profile_keeps_trailing_semicolon_in_segment_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    for (input, expected) in [
        (&b"nihkb;"[..], vec![0, 2, 4, 6]),
        // `cb` is a valid Microsoft shuangpin pair and must win over pairing the final `b` with the trailing semicolon.
        (&b"nihcb;"[..], vec![0, 2, 3, 5, 6]),
    ] {
        let mut options = options(dir.path());
        options.scheme = 1;
        options.shuangpin_profile = 3;
        let mut session = Session::new(&options).unwrap();
        type_text(&mut session, input);
        assert_eq!(session.snapshot().unwrap().segment_raw_boundaries, expected);
    }
}

/// A keyboard face labels its letter keys with the units they carry, read from the profile the session runs: this asks the session for its profile name instead of assuming the option index and the name agree.
#[test]
fn shuangpin_key_hints_describe_the_profile_the_session_runs() {
    let dir = tempfile::tempdir().unwrap();
    let mut seen: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for profile in 0..4 {
        let mut options = options(dir.path());
        options.scheme = 1;
        options.shuangpin_profile = profile;
        let session = Session::new(&options).unwrap();
        let name = session.snapshot().unwrap().shuangpin_profile;
        let hints: Vec<(String, String)> = shuangpin_key_hints(&name)
            .into_iter()
            .map(|entry| (entry.key, entry.hint))
            .collect();
        assert!(
            hints.len() >= 26,
            "{name} labelled only {} keys",
            hints.len()
        );
        for (key, hint) in &hints {
            assert!(
                key.len() == 1 && ("A"..="Z").contains(&key.as_str()) || key == ";",
                "{name} produced a hint for {key:?}, which is not a letter key"
            );
            assert!(!hint.is_empty(), "{name} key {key} carries an empty hint");
            // " / " separates initials from finals, so it appears at most once.
            assert!(
                hint.matches(" / ").count() <= 1,
                "{name} key {key} hint {hint:?} reads as more than two sides"
            );
        }
        seen.push((name, hints));
    }
    for (index, (name, hints)) in seen.iter().enumerate() {
        for (other_name, other_hints) in seen.iter().skip(index + 1) {
            assert_ne!(
                hints, other_hints,
                "{name} and {other_name} produced the same key face"
            );
        }
    }
}

#[test]
fn shuangpin_key_hints_reject_an_unknown_profile() {
    assert!(shuangpin_key_hints("").is_empty());
    assert!(shuangpin_key_hints("xiaohe-v2").is_empty());
    assert!(shuangpin_key_hints("quanpin").is_empty());
    assert!(shuangpin_key_hints("Cantonese").is_empty());
    assert!(shuangpin_key_hints("cantonese_shuangpin").is_empty());
}

/// 评测工具靠它把全拼用例编成双拼按键：按名字取内置方案，`custom` 和不认识的名字没有表可编。
#[test]
fn encode_shuangpin_uses_the_named_builtin_profile() {
    assert_eq!(
        encode_shuangpin("ni'hao", "xiaohe").as_deref(),
        Some("ni'hc")
    );
    assert_eq!(
        encode_shuangpin("a'ming", "microsoft").as_deref(),
        Some("oa'm;")
    );
    for profile in ["custom", "", "quanpin", "xiaohe-v2"] {
        assert_eq!(encode_shuangpin("ni'hao", profile), None, "{profile}");
    }
    assert_eq!(encode_shuangpin("ni'bad", "xiaohe"), None);
}

/// 音节表与方案无关：首道双拼编不出 `den`（`en` 和 `ia` 同在 `k` 上，解回 `dia`），`den` 仍是音节。
#[test]
fn shuangpin_syllables_do_not_depend_on_the_profile() {
    for syllable in ["de", "den", "a", "na", "zhuang", "yo"] {
        assert!(is_shuangpin_syllable(syllable), "{syllable}");
    }
    for piece in ["", "d", "zhei", "ni'hao", "xyz"] {
        assert!(!is_shuangpin_syllable(piece), "{piece}");
    }
    assert_eq!(encode_shuangpin("den", "shoudao"), None);
    assert_eq!(encode_shuangpin("den", "xiaohe").as_deref(), Some("df"));
}

/// 内置方案里只有微软双拼用 `;` 键；`custom` 和不认识的名字没有表，答不了。
#[test]
fn shuangpin_uses_semicolon_follows_the_builtin_table() {
    for (profile, expected) in [
        ("xiaohe", false),
        ("ziranma", false),
        ("shoudao", false),
        ("microsoft", true),
        ("smart_abc", false),
    ] {
        assert_eq!(
            shuangpin_uses_semicolon(profile),
            Some(expected),
            "{profile}"
        );
    }
    for profile in ["custom", "", "quanpin"] {
        assert_eq!(shuangpin_uses_semicolon(profile), None, "{profile}");
    }
}

#[test]
fn all_shuangpin_profiles_accept_yo_as_one_syllable() {
    let dir = tempfile::tempdir().unwrap();
    for profile in 0..4 {
        let mut options = options(dir.path());
        options.scheme = 1;
        options.shuangpin_profile = profile;
        let mut session = Session::new(&options).unwrap();
        type_text(&mut session, b"yo");
        let snapshot = session.snapshot().unwrap();
        assert_eq!(snapshot.editing_text, "yo");
        assert_eq!(snapshot.preedit, "yo", "yo was split: {snapshot:?}");
    }
}

#[test]
fn real_engine_handles_unicode_mode_without_a_dictionary_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(&options(dir.path())).unwrap();
    assert!(session.character(b'U', true).unwrap().handled);
    for character in b"4e2d" {
        assert!(session.character(*character, false).unwrap().handled);
    }
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.local_mode, "unicode");
    assert!(snapshot
        .candidates
        .iter()
        .any(|candidate| candidate == "中"));
    let result = session.select(0).unwrap();
    assert!(result.has_commit);
    assert_eq!(result.commit, "中");
    assert!(session.snapshot().unwrap().preedit.is_empty());
    assert_eq!(session.snapshot().unwrap().local_mode, "none");
}

/// 宿主拿 `shuangpin_profile` 画键面、算键盘外观的缓存键，九宫格组字途中它也得是会话跑的方案名；核心快照这时留空，门面不能照抄。
#[test]
fn snapshot_names_the_shuangpin_profile_while_a_grid_composes() {
    let dir = tempfile::tempdir().unwrap();
    let mut options = options(dir.path());
    options.scheme = 1;
    options.shuangpin_profile = crate::ShuangpinProfileKind::Ziranma as u8;
    let mut session = Session::new(&options).unwrap();
    let table =
        crate::resolve_fourteen_key_shuangpin(crate::ShuangpinProfileKind::Ziranma, None).unwrap();
    session
        .set_key_grid(Some(crate::KeyGrid::FourteenKeyShuangpin(table)))
        .unwrap();
    assert_eq!(session.snapshot().unwrap().shuangpin_profile, "ziranma");
    assert!(session.grid_key(b'n').unwrap().handled);
    let snapshot = session.snapshot().unwrap();
    assert!(snapshot.grid_composing);
    assert_eq!(snapshot.shuangpin_profile, "ziranma");
}

/// `japanese_dictionary` 指向资源目录之外的模型时读那一份；为空时仍读资源目录里的 `msime-japanese.dat`，两处都没有就只给假名行。
#[test]
fn the_japanese_model_path_overrides_the_resource_copy() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 3;

    let empty = japanese_candidates(&value);
    assert!(empty.iter().any(|word| word == "かな"));
    assert!(!empty.iter().any(|word| word == "甲"));

    let downloaded = dir.path().join("packs").join(crate::assets::JAPANESE_MODEL);
    std::fs::create_dir_all(downloaded.parent().unwrap()).unwrap();
    std::fs::write(&downloaded, JAPANESE_MODEL_KANA).unwrap();
    value.japanese_dictionary = downloaded.to_str().unwrap().to_owned();
    assert!(japanese_candidates(&value).iter().any(|word| word == "甲"));

    let other = tempfile::tempdir().unwrap();
    let mut value = options(other.path());
    value.scheme = 3;
    std::fs::write(
        Path::new(&value.resources).join(crate::assets::JAPANESE_MODEL),
        JAPANESE_MODEL_KANA,
    )
    .unwrap();
    assert!(japanese_candidates(&value).iter().any(|word| word == "甲"));
}

#[test]
fn cantonese_is_unavailable_without_its_dictionary() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 5;
    let error = Session::new(&value).err().expect("no msime-cantonese.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );
    value.cantonese_dictionary = dir.path().join("missing.db").to_str().unwrap().to_owned();
    let error = Session::new(&value)
        .err()
        .expect("missing msime-cantonese.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );
    assert!(!dir.path().join("missing.db").exists());
}

#[test]
fn scheme_eight_is_tibetan_and_needs_no_dictionary() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 8;
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"bod");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.preedit, "བོད");
    assert_eq!(snapshot.scheme, 8);
    let space = session.command(Command::CommitCandidate).unwrap();
    assert!(space.handled);
    assert_eq!(space.commit, "བོད་");
    value.scheme = 10;
    let error = Session::new(&value).err().expect("scheme ten");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::UNSUPPORTED_INPUT_SCHEME
    );
}

#[test]
fn zhuyin_is_unavailable_without_its_dictionary() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 6;
    let error = Session::new(&value).err().expect("no msime-zhuyin.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );
    value.zhuyin_dictionary = dir.path().join("missing.db").to_str().unwrap().to_owned();
    let error = Session::new(&value).err().expect("missing msime-zhuyin.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );
    assert!(!dir.path().join("missing.db").exists());
}

#[test]
fn stroke_is_unavailable_without_its_dictionary() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 9;
    let error = Session::new(&value).err().expect("no msime-stroke.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );
    value.stroke_dictionary = dir.path().join("missing.db").to_str().unwrap().to_owned();
    let error = Session::new(&value).err().expect("missing msime-stroke.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );
    assert!(!dir.path().join("missing.db").exists());
}

#[test]
fn commit_raw_applies_windows_english_learning_policy() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let mut session = Session::new(&value).unwrap();
    session.set_dedicated_english(true).unwrap();
    for character in b"hello" {
        assert!(session.character(*character, false).unwrap().handled);
    }
    let result = session.command(Command::CommitRaw).unwrap();
    assert_eq!(result.commit, "hello");
    assert_eq!(result.diagnostic, "");
    let learned: String = Connection::open(Path::new(&value.dictionaries).join("msime-english.db"))
        .unwrap()
        .query_row(
            "SELECT display FROM english_words WHERE word='hello'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(learned, "hello");
}

#[test]
fn raw_commit_without_learning_leaves_the_english_dictionary_alone() {
    for dedicated in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let value = options(dir.path());
        let mut session = Session::new(&value).unwrap();
        session.set_dedicated_english(dedicated).unwrap();
        for character in b"hello" {
            assert!(session.character(*character, false).unwrap().handled);
        }
        let result = session.command(Command::CommitRawWithoutLearning).unwrap();
        assert!(result.handled && result.has_commit);
        assert_eq!(result.commit, "hello");
        assert!(session.snapshot().unwrap().preedit.is_empty());
        assert_eq!(english_word_count(&value, "hello"), 0);
    }
}

#[test]
fn complete_pinyin_raw_commit_does_not_learn_as_english() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let mut session = Session::new(&value).unwrap();
    for character in b"ni" {
        assert!(session.character(*character, false).unwrap().handled);
    }
    assert_eq!(session.command(Command::CommitRaw).unwrap().commit, "ni");
    let database = Path::new(&value.dictionaries).join("msime-english.db");
    if database.exists() {
        let count: i64 = Connection::open(database)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='english_words'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
    }
}

#[test]
fn incomplete_pinyin_raw_commit_is_learned_as_an_english_word() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"xyz");
    let result = session.command(Command::CommitRaw).unwrap();
    assert_eq!(result.commit, "xyz");
    assert_eq!(result.diagnostic, "");
    assert_eq!(english_word_count(&value, "xyz"), 1);
}

/// 九宫格组字时回车上屏的不是用户逐个打出的字母：九键是数字，14 键是结束组字后的首选（没有候选时是组码 `bugao`），都不学成英文词，也不报学不进去。
#[test]
fn grid_raw_commit_is_not_learned_as_an_english_word() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let mut session = Session::new(&value).unwrap();
    session.set_nine_key_enabled(true).unwrap();
    type_text(&mut session, b"64426");
    let result = session.command(Command::CommitRaw).unwrap();
    assert_eq!(result.commit, "64426");
    assert_eq!(result.diagnostic, "");

    session
        .set_key_grid(Some(crate::KeyGrid::FourteenKey))
        .unwrap();
    for letter in b"nihao" {
        assert!(session.grid_key(*letter).unwrap().handled);
    }
    let result = session.command(Command::CommitRaw).unwrap();
    assert!(result.has_commit);
    assert_eq!(result.diagnostic, "");
    assert!(session.snapshot().unwrap().editing_text.is_empty());
    assert_eq!(english_word_count(&value, &result.commit), 0);
    assert_eq!(english_word_count(&value, "bugao"), 0);
}

/// bridge.cpp:1332-1359: Enter in any local mode learns the committed letters as an English word. Local modes are entered only from the pinyin schemes, whose segmentation is empty while one is active, so the incomplete-pinyin rule would learn the word too; this pins the outcome the two rules share.
#[test]
fn local_mode_raw_commit_is_learned_as_an_english_word() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let mut session = Session::new(&value).unwrap();
    assert!(session.character(b'Y', true).unwrap().handled);
    type_text(&mut session, b"rustacean");
    assert_eq!(session.snapshot().unwrap().local_mode, "temporary_english");
    let result = session.command(Command::CommitRaw).unwrap();
    assert!(result.has_commit);
    // 回车上屏的是所见预编辑：临时英文的入口字母 `Y` 算文本（#7616）；进词库的词仍不带它。
    assert_eq!(result.commit, "Yrustacean");
    assert_eq!(result.diagnostic, "");
    assert_eq!(english_word_count(&value, "rustacean"), 1);
}

/// 网址不是英文单词：网址模式下 Enter 上屏整段网址，不写进英文词库。五笔 `http` 加 `s` 进入网址模式，预编辑 `https` 全是字母，没有排除时会被当作英文单词学进词库。
#[test]
fn url_enter_is_not_learned_as_english() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 2;
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"https");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.local_mode, "url");
    assert_eq!(snapshot.preedit, "https");
    let result = session.command(Command::CommitRaw).unwrap();
    assert!(result.has_commit);
    assert_eq!(result.commit, "https");
    assert_eq!(result.diagnostic, "");
    assert_eq!(english_word_count(&value, "https"), 0);
}

/// bridge.cpp:1345-1348: in temporary Japanese the word is learned with its `R` trigger put back in front, so the letters typed in that mode stay apart from the same letters typed as English.
#[test]
fn temporary_japanese_raw_commit_learns_with_the_r_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let mut session = Session::new(&value).unwrap();
    assert!(session.character(b'R', true).unwrap().handled);
    type_text(&mut session, b"kk");
    assert_eq!(session.snapshot().unwrap().local_mode, "temporary_japanese");
    let result = session.command(Command::CommitRaw).unwrap();
    assert!(result.has_commit);
    // 回车上屏所见预编辑，入口字母 `R` 算文本（#7616）；词库里学的仍是不带标记、带 `r` 前缀的词（bridge.cpp:1349-1357）。
    assert_eq!(result.commit, "Rkk");
    assert_eq!(result.diagnostic, "");
    assert_eq!(english_word_count(&value, "rkk"), 1);
    assert_eq!(english_word_count(&value, "kk"), 0);
}

/// Windows `input.enter_learns_english_word` 出厂为开：回车上屏输入的英文词写进英文词库；
/// 关掉后回车照常上屏，只是不学词。
#[test]
fn enter_learns_english_word_follows_the_preference() {
    for enabled in [false, true] {
        for (route, typed, committed, learned) in [
            ("dedicated", "hello", "hello", "hello"),
            ("incomplete_pinyin", "xyz", "xyz", "xyz"),
            ("temporary_english", "Yrustacean", "Yrustacean", "rustacean"),
            ("temporary_japanese", "Rkk", "Rkk", "rkk"),
            ("complete_pinyin", "ni", "ni", "ni"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut value = options(dir.path());
            value.learn_english_on_enter = enabled;
            let mut session = Session::new(&value).unwrap();
            session.set_dedicated_english(route == "dedicated").unwrap();
            for byte in typed.bytes() {
                assert!(
                    session
                        .character(byte, byte.is_ascii_uppercase())
                        .unwrap()
                        .handled
                );
            }
            let result = session.command(Command::CommitRaw).unwrap();
            assert!(result.handled && result.has_commit, "{route}");
            assert_eq!(result.commit, committed, "{route}");
            assert_eq!(result.diagnostic, "", "{route}");
            assert_eq!(
                english_word_count(&value, learned),
                i64::from(enabled && route != "complete_pinyin"),
                "{route}"
            );
        }
    }
}

/// bridge.cpp:1349-1357: a local-mode commit that is not an English word (here the Unicode mode's hex digits) is still committed; the failed learning is reported beside it rather than undoing it.
#[test]
fn unlearnable_local_mode_raw_commit_reports_the_diagnostic_but_still_commits() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let mut session = Session::new(&value).unwrap();
    assert!(session.character(b'U', true).unwrap().handled);
    type_text(&mut session, b"4e2d");
    let result = session.command(Command::CommitRaw).unwrap();
    assert!(result.handled && result.has_commit);
    assert!(!result.commit.is_empty());
    assert_eq!(
        result.diagnostic,
        crate::diagnostics::ENGLISH_WORD_NOT_LEARNED
    );
    assert_eq!(result.diagnostic, "English word could not be learned.");
    assert!(session.snapshot().unwrap().preedit.is_empty());
}

/// `enabled_schemes` 原样交给会话。双拼不在其中时双拼键位不校验，不合法的值按小鹤处理；双拼在其中时照旧报错。
#[test]
fn session_options_skip_the_shuangpin_profile_without_shuangpin() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = crate::SchemeType::Wubi as u8;
    value.shuangpin_profile = 200;
    assert_eq!(
        super::super::options::session_options(&value)
            .unwrap_err()
            .to_string(),
        "Unsupported shuangpin profile"
    );

    value.enabled_schemes = crate::SchemeSet::of(&[crate::SchemeType::Wubi]);
    let mapped = super::super::options::session_options(&value).unwrap();
    assert_eq!(mapped.enabled_schemes, value.enabled_schemes);
    assert_eq!(
        mapped.shuangpin_profile,
        crate::ShuangpinProfileKind::Xiaohe
    );
    let session = Session::new(&value).unwrap();
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.scheme, crate::SchemeType::Wubi as u8);
    assert_eq!(snapshot.shuangpin_profile, "xiaohe");
    assert!(!snapshot.microsoft_shuangpin);

    value.scheme = crate::SchemeType::Quanpin as u8;
    assert_eq!(
        Session::new(&value).err().unwrap().to_string(),
        "Input scheme is not enabled"
    );
}

#[test]
fn hanzi_to_pinyin_reads_the_generation_dictionary() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    Connection::open(Path::new(&value.dictionaries).join("msime-pinyin.db"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
             INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',100);",
        )
        .unwrap();
    assert_eq!(hanzi_to_pinyin(&value, "你好"), "ni'hao");
    assert_eq!(hanzi_to_pinyin(&value, "hello"), "");
}

/// helpcode_utils.cpp:57-67: a table that exists but cannot be read gives an empty keymap, so the host still gets a session, only without helpcode annotations.
#[test]
fn an_unreadable_helpcode_table_still_creates_the_session() {
    let root = tempfile::tempdir().unwrap();
    let options = helpcode_fixture(root.path(), "", "");
    let table = Path::new(&options.resources).join("helpcodes/zrm_helpcode_big_unique.txt");
    std::fs::remove_file(&table).unwrap();
    std::fs::create_dir(&table).unwrap();
    let mut session = Session::new(&options).expect("an unreadable table failed the session");
    type_text(&mut session, b"nihao");
    let view = session.snapshot().unwrap();
    assert!(!view.candidates.is_empty());
    assert!(
        view.candidate_annotations.iter().all(String::is_empty),
        "{:?}",
        view.candidate_annotations
    );
}

#[test]
fn wubi_reverse_codes_follow_the_selected_profile() {
    let root = tempfile::tempdir().unwrap();
    let mut options = helpcode_fixture(
        root.path(),
        "CREATE TABLE wubi98(key TEXT,value TEXT,weight INTEGER);
         INSERT INTO wubi86 VALUES('wqvb','你好',300);
         INSERT INTO wubi98 VALUES('abcd','你好',300);",
        "",
    );
    options.wubi_profile = 1;
    // 反查只在五笔方案里显示，所以用五笔混输拼音来看拼音候选按所选版本反查。
    options.scheme = SchemeType::Wubi as u8;
    options.wubi_mixed_pinyin = true;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"nihao");
    let view = session.snapshot().unwrap();
    let index = view
        .candidates
        .iter()
        .position(|word| word == "你好")
        .unwrap();
    assert!(view.candidate_annotations[index].contains("abcd"));
    assert!(!view.candidate_annotations[index].contains("wqvb"));
}

#[test]
fn wubi_reverse_code_fast_path_requires_the_display_word_identity() {
    let root = tempfile::tempdir().unwrap();
    let mut options = helpcode_fixture(
        root.path(),
        "INSERT INTO wubi86 VALUES('wqvb','你好',300),('wqbb','父子',200);",
        "",
    );
    options.scheme = SchemeType::Wubi as u8;
    options.show_helpcode = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"wq");
    let snapshot = session.snapshot().unwrap();
    assert!(!snapshot.candidates.is_empty());
    for (index, candidate) in snapshot.candidates.iter().enumerate() {
        assert_eq!(
            session.candidate_wubi_code_for_display(index, candidate),
            snapshot
                .candidate_annotations
                .get(index)
                .and_then(|annotation| annotation.split_whitespace().next()),
            "同座候选应复用已有反查码"
        );
        assert!(
            session
                .candidate_wubi_code_for_display(index, "另一个词")
                .is_none(),
            "词面不一致时不得读取该座位的反查码"
        );
    }
    if snapshot.candidates.len() > 1 {
        let other = &snapshot.candidates[1];
        assert_eq!(
            session.candidate_wubi_code_for_display(0, other),
            snapshot.candidate_annotations[1].split_whitespace().next(),
            "座位错位时应回退到按词查找"
        );
    }
}

#[test]
fn wubi_reverse_code_fast_path_requires_full_candidate_identity() {
    let root = tempfile::tempdir().unwrap();
    let mut options = helpcode_fixture(
        root.path(),
        "INSERT INTO wubi86 VALUES('wqvb','你好',300);",
        "",
    );
    options.scheme = SchemeType::Wubi as u8;
    options.show_helpcode = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"wq");
    let snapshot = session.snapshot().unwrap();
    let index = snapshot
        .candidates
        .iter()
        .position(|candidate| candidate == "你好")
        .unwrap();
    let different_identity = WordItem::new(
        "different",
        "你好",
        0,
        CandidateSource::Database,
        "different",
    );

    assert_eq!(
        session.candidate_wubi_code_for_display_item(index, &different_identity),
        None,
        "同词面但候选身份不同，不得复用该座位的反查码"
    );
}

#[test]
fn hiding_helpcode_restores_correction_annotations() {
    let root = tempfile::tempdir().unwrap();
    let mut options = helpcode_fixture(
        root.path(),
        "CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);
         INSERT INTO tbl_2_s VALUES('shang''hao','sh','上好',100);",
        "上=ab\n好=cd\n",
    );
    for visible in [true, false, true] {
        options.show_helpcode = visible;
        let mut session = Session::new(&options).unwrap();
        // Same transposition the reference's pinyin correction tests use.
        type_text(&mut session, b"sahnghao");
        let view = session.snapshot().unwrap();
        let index = view
            .candidates
            .iter()
            .position(|text| text == "上好")
            .unwrap_or_else(|| panic!("{:?}", view.candidates));
        let annotation = &view.candidate_annotations[index];
        assert!(view.candidate_corrected[index]);
        if visible {
            assert!(!annotation.is_empty());
            assert_ne!(annotation, "sahnghao");
        } else {
            assert_eq!(annotation, "sahnghao");
        }
    }
}

/// 98 五笔会话读 `wubi98`，选词的学习记录归入 `wubi98`，不碰 `wubi86`。
#[test]
fn a_wubi98_session_reads_and_learns_into_wubi98() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 2;
    value.wubi_profile = 1;
    value.learning = true;
    for directory in [&value.resources, &value.dictionaries] {
        Connection::open(Path::new(directory).join("msime-pinyin.db"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
                 INSERT INTO wubi86 VALUES('kg','甲',300);
                 CREATE TABLE wubi98(key TEXT,value TEXT,weight INTEGER);
                 INSERT INTO wubi98 VALUES('kg','乙',300),('kg','丙',100);
                 CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);",
            )
            .unwrap();
    }
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"kg");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.candidates, vec!["乙", "丙"]);
    assert!(session.select(1).unwrap().has_commit);
    drop(session);
    let journal = Connection::open(Path::new(&value.user_data).join("msime_user.db")).unwrap();
    let count = |dictionary: &str| -> i64 {
        journal
            .query_row(
                "SELECT count(*) FROM user_dictionary_operations WHERE dictionary=?1",
                [dictionary],
                |row| row.get(0),
            )
            .unwrap()
    };
    assert_eq!(count("wubi98"), 1);
    assert_eq!(count("wubi"), 0);
}

// The C++ wrote the queued personal context from `atexit`; here the dropped session writes it, so a host that quits within the ~2 s flush delay of its last pick keeps it.
#[test]
fn dropping_a_session_writes_its_queued_personal_context() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.learning = true;
    let rows = [
        ("ni", "甲", 300),
        ("ni", "丙", 100),
        ("hao", "子", 300),
        ("hao", "寅", 100),
    ];
    for directory in [&value.resources, &value.dictionaries] {
        let main = Connection::open(Path::new(directory).join("msime-pinyin.db")).unwrap();
        main.execute_batch(
            "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
             CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);",
        )
        .unwrap();
        for (key, word, weight) in rows {
            let table = crate::user_dictionary::journal::pinyin_table(key).unwrap();
            main.execute_batch(&format!(
                "CREATE TABLE IF NOT EXISTS \"{table}\"(key TEXT,jp TEXT,value TEXT,weight INTEGER);"
            ))
            .unwrap();
            main.execute(
                &format!("INSERT INTO \"{table}\" VALUES(?1,?2,?3,?4)"),
                (key, &key[..1], word, weight),
            )
            .unwrap();
        }
    }
    let mut session = Session::new(&value).unwrap();
    for (typed, word) in [(&b"ni"[..], "丙"), (&b"hao"[..], "寅")] {
        type_text(&mut session, typed);
        let snapshot = session.snapshot().unwrap();
        let index = snapshot
            .candidates
            .iter()
            .position(|candidate| candidate == word)
            .unwrap_or_else(|| panic!("{word} is not offered: {:?}", snapshot.candidates));
        assert!(session.select(index).unwrap().has_commit);
    }
    drop(session);
    let count: i64 = Connection::open(Path::new(&value.user_data).join("msime_user.db"))
        .unwrap()
        .query_row(
            "SELECT count FROM personal_bigram WHERE previous='丙' AND word='寅'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 2);
}

/// test_personal_context_input_session.cpp:816-827: a journal that cannot be written keeps the commit and reports the personal context, without any of the input text. Frequency learning is off so its own diagnostic cannot take the slot first.
#[test]
fn a_failed_personal_context_write_keeps_the_commit_with_a_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.learning = true;
    value.frequency_mode = "disabled".into();
    for directory in [&value.resources, &value.dictionaries] {
        Connection::open(Path::new(directory).join("msime-pinyin.db"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
                 INSERT INTO tbl_1_n VALUES('ni','n','甲',300),('ni','n','丙',100);
                 CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
                 CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);",
            )
            .unwrap();
    }
    std::fs::create_dir(Path::new(&value.user_data).join("msime_user.db")).unwrap();
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"ni");
    let snapshot = session.snapshot().unwrap();
    let index = snapshot
        .candidates
        .iter()
        .position(|candidate| candidate == "甲")
        .unwrap_or_else(|| panic!("甲 is not offered: {:?}", snapshot.candidates));
    let result = session.select(index).unwrap();
    assert!(result.handled && result.has_commit);
    assert_eq!(result.commit, "甲");
    assert_eq!(
        result.diagnostic,
        crate::diagnostics::PERSONAL_CONTEXT_NOT_PERSISTED
    );
    assert!(!result.diagnostic.contains('甲') && !result.diagnostic.contains("ni"));
}

/// local_database.cpp:34-38,63-66 opened msime's generation dictionary once per local-mode query, so nothing held it after the sessions were gone. A reset or snapshot restore replaces `msime-pinyin.db` at the same path once every session is dropped (Windows needs the handle closed to rename it), and the next session must read the new file.
#[test]
fn local_mode_reads_follow_a_dictionary_replaced_after_the_sessions_are_gone() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let dictionary = |path: &Path, phrase: &str| {
        Connection::open(path)
            .unwrap()
            .execute_batch(&format!(
                "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
                 CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);
                 INSERT INTO quick_parases VALUES('kx','{phrase}',10);"
            ))
            .unwrap();
    };
    let main = Path::new(&value.dictionaries).join("msime-pinyin.db");
    dictionary(
        &Path::new(&value.resources).join("msime-pinyin.db"),
        "旧短语",
    );
    dictionary(&main, "旧短语");
    let phrases = || {
        let mut session = Session::new(&value).unwrap();
        assert!(session.character(b'K', true).unwrap().handled);
        type_text(&mut session, b"kx");
        let snapshot = session.snapshot().unwrap();
        assert_eq!(snapshot.local_mode, "quick_phrase");
        snapshot.candidates
    };
    assert!(phrases().contains(&"旧短语".to_owned()));
    let staged = dir.path().join("replacement.db");
    dictionary(&staged, "新短语");
    std::fs::rename(&staged, &main).unwrap();
    let candidates = phrases();
    assert!(
        candidates.contains(&"新短语".to_owned()) && !candidates.contains(&"旧短语".to_owned()),
        "the replaced dictionary is still read: {candidates:?}"
    );
}

/// user_dictionary_journal.cpp:445-452: the reference opened msime's journal per call, so no thread kept it open. A one-shot call releases its thread's cached journal on return, a dropped session releases it too, and a live session keeps it for the keystroke path.
#[test]
fn journal_handles_are_released_when_a_thread_is_done_with_them() {
    use crate::user_dictionary::journal::{cache_generation, thread_holds_journal};
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.learning = true;
    for directory in [&value.resources, &value.dictionaries] {
        Connection::open(Path::new(directory).join("msime-pinyin.db"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
                 INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',200),('ni''hao','nh','拟好',100);",
            )
            .unwrap();
    }

    // A pool thread editing the dictionary keeps nothing open afterwards, whatever the call returned.
    let edit = value.clone();
    std::thread::spawn(move || {
        let entry = DictionaryEntry {
            kind: DictionaryKind::Pinyin,
            key: "ni'hao".into(),
            value: "你蒿".into(),
            weight: 100_000,
        };
        dictionary_edit(&edit, None, Some(&entry), "release-test").unwrap();
        assert!(!thread_holds_journal());
        assert!(dictionary_state_revision(&edit).is_ok());
        assert!(!thread_holds_journal());
    })
    .join()
    .unwrap();

    let mut session = Session::new(&value).unwrap();
    let generation = cache_generation();
    type_text(&mut session, b"nihao");
    let snapshot = session.snapshot().unwrap();
    let index = snapshot
        .candidates
        .iter()
        .position(|word| word == "拟好")
        .unwrap();
    session.select(index).unwrap();
    // Another test closing every journal meanwhile takes the parked connection away.
    assert!(thread_holds_journal() || cache_generation() != generation);
    drop(session);
    assert!(!thread_holds_journal());
}

/// Enter in the expression, command and mention modes commits what was typed, and unlike the other local modes learns none of it as an English word: arithmetic, a trigger or a mention key is not a word the user spelled.
#[test]
fn generated_local_mode_raw_commits_are_not_learned() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = generated_mode_options(dir.path());
    value.learning = true;
    let mut session = Session::new(&value).unwrap();
    for (entry, shift, input, expected) in [
        (b'V', true, &b"1+"[..], "V1+"),
        (b'/', false, &b"xyz"[..], "/xyz"),
        (b'@', false, &b"bob"[..], "@bob"),
    ] {
        assert!(session.character(entry, shift).unwrap().handled);
        type_text(&mut session, input);
        let result = session.command(Command::CommitRaw).unwrap();
        assert_eq!(result.commit, expected);
        assert_eq!(result.diagnostic, "");
        for word in [expected, &expected[1..]] {
            assert_eq!(english_word_count(&value, word), 0, "{word}");
        }
    }
}

/// 只有日文、越南文或藏文的方案集合不读 msime-pinyin.db：资源目录里只有 `msime-english.db` 也能准备代次、建会话、打字，代次里始终没有 msime-pinyin.db。个人词库只收英文词，拼音和快捷短语直接说明没有中文词库；重置和快照导入都只换回、回放英文词库。
#[test]
fn schemes_without_the_main_dictionary_run_on_english_alone() {
    let root = tempfile::tempdir().unwrap();
    let resources = root.path().join("resources");
    std::fs::create_dir_all(&resources).unwrap();
    Connection::open(resources.join("msime-english.db"))
        .unwrap()
        .execute_batch(&format!(
            "{ENGLISH_SCHEMA} INSERT INTO english_words VALUES('word','word',100);"
        ))
        .unwrap();
    for (content_id, scheme, code, input, preedit) in [
        ("japanese", SchemeType::JapaneseRomaji, 3, &b"ka"[..], ""),
        (
            "vietnamese",
            SchemeType::Vietnamese,
            7,
            &b"tieengs"[..],
            "tiếng",
        ),
        ("tibetan", SchemeType::Tibetan, 8, &b"bod"[..], "བོད"),
    ] {
        let set = crate::types::SchemeSet::of(&[scheme]);
        let user = root.path().join(content_id).join("user");
        let mut prepared = prepare_options_for(
            resources.to_str().unwrap(),
            user.to_str().unwrap(),
            root.path().join(content_id).join("cache").to_str().unwrap(),
            content_id,
            set,
        )
        .unwrap();
        assert_eq!(prepared.enabled_schemes, set);
        let dictionaries = Path::new(&prepared.dictionaries).to_owned();
        assert!(dictionaries.join("msime-english.db").is_file());
        assert!(!dictionaries.join("msime-pinyin.db").exists());
        // 集合外的方案（缺省的全拼）建不了会话；本版本的方案照常。
        assert!(Session::new(&prepared).is_err());
        prepared.scheme = code;
        let mut session = Session::new(&prepared).unwrap();
        type_text(&mut session, input);
        let snapshot = session.snapshot().unwrap();
        assert_eq!(snapshot.scheme, code, "{content_id}");
        if scheme == SchemeType::JapaneseRomaji {
            assert_eq!(snapshot.reading, "か");
        } else {
            assert_eq!(snapshot.preedit, preedit, "{content_id}");
        }
        drop(session);
        assert!(!dictionaries.join("msime-pinyin.db").exists());

        let entry = |kind, key: &str, value: &str| DictionaryEntry {
            kind,
            key: key.into(),
            value: value.into(),
            weight: 10,
        };
        dictionary_edit(
            &prepared,
            None,
            Some(&entry(DictionaryKind::English, "zzfixture", "Zzfixture")),
            "add-english",
        )
        .unwrap();
        for kind in [DictionaryKind::Pinyin, DictionaryKind::QuickPhrase] {
            let key = if kind == DictionaryKind::Pinyin {
                "ni'hao"
            } else {
                "dh"
            };
            assert_eq!(
                dictionary_edit(&prepared, None, Some(&entry(kind, key, "你好")), "")
                    .unwrap_err()
                    .to_string(),
                "This input method has no Chinese dictionary; only English words can be edited"
            );
        }
        let listed = dictionary_entries(&prepared, 0, 10).unwrap();
        assert_eq!(listed.entries.len(), 1);
        assert_eq!(listed.entries[0].kind, DictionaryKind::English);
        assert!(
            dictionary_table_entries(&prepared, DictionaryKind::Pinyin, "nihao", 0, 10)
                .unwrap()
                .entries
                .is_empty()
        );

        // 快照导入：拼音行收进日志但不回放，英文行回放进新代次的英文词库。
        let generation = root.path().join(content_id).join("snapshot");
        let staged = stage_dictionary_state(
            &prepared,
            generation.to_str().unwrap(),
            "restored",
            10,
            [
                DictionaryStateRecord::Entry {
                    kind: DictionaryKind::Pinyin,
                    key: "ni'hao".into(),
                    value: "你好".into(),
                    weight: 50,
                    display: String::new(),
                    deleted: false,
                    user_inserted: true,
                },
                DictionaryStateRecord::Entry {
                    kind: DictionaryKind::English,
                    key: "zzrestored".into(),
                    value: "Zzrestored".into(),
                    weight: 60,
                    display: "Zzrestored".into(),
                    deleted: false,
                    user_inserted: true,
                },
            ]
            .into_iter()
            .map(Ok),
        )
        .unwrap();
        let staged_dictionaries = Path::new(&staged.dictionaries);
        assert!(!staged_dictionaries.join("msime-pinyin.db").exists());
        let restored: i64 = Connection::open(staged_dictionaries.join("msime-english.db"))
            .unwrap()
            .query_row(
                "SELECT weight FROM english_words WHERE word='zzrestored' AND display='Zzrestored'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(restored, 60);
        let listed = dictionary_entries(&staged, 0, 10).unwrap();
        assert_eq!(
            listed
                .entries
                .iter()
                .map(|entry| entry.key.as_str())
                .collect::<Vec<_>>(),
            ["zzrestored"]
        );

        reset_learned_data(&prepared).unwrap();
        assert!(dictionary_entries(&prepared, 0, 10)
            .unwrap()
            .entries
            .is_empty());
        assert!(!dictionaries.join("msime-pinyin.db").exists());
    }
}

#[test]
fn the_pinyin_lookup_follows_the_wubi_profile() {
    let root = tempfile::tempdir().unwrap();
    let mut options = pinyin_lookup_options(root.path());
    options.wubi_profile = 1;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"znihao");
    let view = session.snapshot().unwrap();
    let annotation = annotation_of(&view, "你好");
    assert!(annotation.contains("abcd"), "{annotation}");
    assert!(!annotation.contains("wqvb"), "{annotation}");
}

#[test]
fn the_pinyin_lookup_learns_nothing() {
    let journal_rows = |options: &EngineOptions| -> i64 {
        let path = Path::new(&options.user_data).join("msime_user.db");
        if !path.exists() {
            return 0;
        }
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM user_dictionary_operations",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0)
    };
    let pick_second = |options: &EngineOptions| {
        let mut session = Session::new(options).unwrap();
        type_text(&mut session, b"znihao");
        let view = session.snapshot().unwrap();
        let index = view
            .candidates
            .iter()
            .position(|word| word == "拟好")
            .unwrap();
        assert!(index > 0, "{:?}", view.candidates);
        assert_eq!(session.select(index).unwrap().commit, "拟好");
    };

    let root = tempfile::tempdir().unwrap();
    let mut options = pinyin_lookup_options(root.path());
    options.learning = true;
    pick_second(&options);
    pick_second(&options);
    assert_eq!(journal_rows(&options), 0);
    // 五笔码照旧，拼音的排序也没被反查里的选择改动。
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"wqvb");
    assert_eq!(session.snapshot().unwrap().candidates, vec!["你好"]);
    session.command(Command::Cancel).unwrap();
    type_text(&mut session, b"znihao");
    let view = session.snapshot().unwrap();
    let first = view
        .candidates
        .iter()
        .position(|word| word == "你好")
        .unwrap();
    let second = view
        .candidates
        .iter()
        .position(|word| word == "拟好")
        .unwrap();
    assert!(first < second, "{:?}", view.candidates);

    // 对照：混输里同样的选择会学习，说明上面的零确实是反查没有学，而不是测不到。
    let control_root = tempfile::tempdir().unwrap();
    let mut control = pinyin_lookup_options(control_root.path());
    control.learning = true;
    control.wubi_mixed_pinyin = true;
    let mut session = Session::new(&control).unwrap();
    type_text(&mut session, b"nihao");
    let view = session.snapshot().unwrap();
    let index = view
        .candidates
        .iter()
        .position(|word| word == "拟好")
        .unwrap();
    session.select(index).unwrap();
    drop(session);
    assert!(journal_rows(&control) > 0);
}

/// #7616：只按了入口键就回车时，上屏的是入口字母本身，去掉标记后没有正文可学——以前会报「英文词学不了」（`Y`），临时日文还会把补出来的 `r` 写进英文词库。
#[test]
fn a_bare_entry_letter_raw_commit_learns_nothing() {
    for (letter, mode, word) in [
        (b'Y', "temporary_english", "y"),
        (b'R', "temporary_japanese", "r"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let value = options(dir.path());
        let mut session = Session::new(&value).unwrap();
        assert!(session.character(letter, true).unwrap().handled);
        assert_eq!(session.snapshot().unwrap().local_mode, mode);
        let result = session.command(Command::CommitRaw).unwrap();
        assert_eq!(result.commit, (letter as char).to_string());
        assert_eq!(result.diagnostic, "");
        assert_eq!(english_word_count(&value, word), 0);
    }
}

#[test]
fn resource_dictionary_browse_distinguishes_missing_files_and_preserves_model_paging() {
    use super::super::dictionary_lookup::{dictionary_resource_entries, ResourceDictionaryKind::*};
    let root = tempfile::tempdir().unwrap();
    let options = options(root.path());
    for kind in [Japanese, Cantonese, Zhuyin, Stroke] {
        let page = dictionary_resource_entries(&options, kind, "", 0, 2).unwrap();
        assert!(!page.available);
        assert!(!page.has_more);
        assert!(page.entries.is_empty());
    }
    let korean = dictionary_resource_entries(&options, KoreanHanja, "", 0, 2).unwrap();
    assert!(korean.available && korean.has_more);
    assert_eq!(korean.entries.len(), 2);
    let bytes = crate::japanese::decoder::test_model::bytes(
        &[
            ("!", "!", 0, 0, 1),
            ("-", "-", 0, 0, 2),
            ("かな", "仮名", 0, 0, 10),
            ("きごう", "※", 0, 0, 1),
            ("にほん", "日本", 0, 0, -10),
            ("にほんご", "日本語", 0, 0, 20),
            ("ー", "ー", 0, 0, 1),
        ],
        1,
        &[0],
    );
    let path = Path::new(&options.resources).join("msime-japanese.dat");
    std::fs::write(&path, &bytes).unwrap();
    for (offset, expected, has_more) in [(0, "仮名", true), (1, "日本", true), (2, "日本語", false)]
    {
        let page = dictionary_resource_entries(&options, Japanese, "", offset, 1).unwrap();
        assert!(page.available);
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].value, expected);
        assert_eq!(page.has_more, has_more);
    }
    let empty = dictionary_resource_entries(&options, Japanese, "※", 0, 1).unwrap();
    assert!(empty.available && empty.entries.is_empty() && !empty.has_more);
    let page = dictionary_resource_entries(&options, Japanese, "日本", 0, 1).unwrap();
    assert!(page.available && page.has_more);
    assert_eq!(page.entries[0].value, "日本");
    let page = dictionary_resource_entries(&options, Japanese, "にほん", 1, 1).unwrap();
    assert!(!page.has_more);
    assert_eq!(page.entries[0].value, "日本語");
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    assert!(dictionary_resource_entries(&options, Japanese, "", 0, 1001).is_err());
    assert!(dictionary_resource_entries(&options, Japanese, "", 1_000_001, 1).is_err());
}

/// The iOS keyboard destroys its session whenever it goes away and builds one on the next appearance; the personal context model survives that only if the session records the journal as it lets go. Not on Windows, where a store that only read the journal records nothing rather than keep a probe connection open.
#[cfg(not(windows))]
#[test]
fn dropping_a_session_records_its_journal_for_the_next_one() {
    let root = tempfile::tempdir().unwrap();
    let options = helpcode_fixture(root.path(), "", "");
    let journal = super::super::options::runtime_paths(&options).user(crate::assets::USER_JOURNAL);
    let connection = Connection::open(&journal).unwrap();
    crate::user_dictionary::journal::ensure_schema(&connection).unwrap();
    connection
        .execute_batch("INSERT INTO personal_bigram(previous,word,count) VALUES('你','好',2);")
        .unwrap();
    drop(connection);
    let store = crate::user_dictionary::ngram_store::PersonalNgramStore::for_journal(&journal);
    drop(Session::new(&options).unwrap());
    assert!(store.settled_for_tests());
}
