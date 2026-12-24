use super::*;
use crate::names::{encode, file_path_ok};

#[test]
fn search_results_keep_valid_public_repositories() {
    let hits = parse_search(include_bytes!("search-sample.json"), PAGE)
        .unwrap()
        .hits;
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].id.to_string(), "unsloth/Qwen3.8-27B-GGUF");
    assert_eq!(hits[0].license.as_deref(), Some("apache-2.0"));
    assert!(hits[0].downloads > 0);

    let odd = br#"[{"id":"../etc/x","downloads":1},{"id":"a/b","private":true},{"id":"ok/fine"}]"#;
    let ids: Vec<_> = parse_search(odd, PAGE)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.id.to_string())
        .collect();
    assert_eq!(ids, ["ok/fine"]);
    assert!(matches!(
        parse_search(b"{\"error\":1}", PAGE),
        Err(HubError::Unreadable)
    ));
}

#[test]
fn the_tree_lists_models_with_their_hashes() {
    let Tree { versions, .. } = parse_tree(include_bytes!("tree-sample.json")).unwrap();
    let names: Vec<_> = versions.iter().map(Version::name).collect();
    assert_eq!(
        names,
        [
            "Qwen3.8-27B-Q8_0.gguf",
            "Qwen3.8-27B-Q4_1.gguf",
            "Qwen3.8-27B-Q4_0.gguf"
        ]
    );
    let files = versions[2].files();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].size, 16_056_478_688);
    assert_eq!(files[0].sha256[..2], [0xed, 0xe1]);
    let repo = RepoId::parse("unsloth/Qwen3.8-27B-GGUF").unwrap();
    assert_eq!(
        files[0].url(&repo, "4af51b3542f775b0a8e4b310bfb3f17e01c306c9"),
        "https://huggingface.co/unsloth/Qwen3.8-27B-GGUF/resolve/\
         4af51b3542f775b0a8e4b310bfb3f17e01c306c9/Qwen3.8-27B-Q4_0.gguf"
    );
}

#[test]
fn whole_models_are_told_from_everything_else() {
    let lfs = |size: u64| format!(r#"{{"oid":"{}","size":{size}}}"#, "ab".repeat(32));
    let big = 1u64 << 30;
    let tree = format!(
        r#"[
        {{"type":"file","path":"m-00001-of-00002.gguf","lfs":{a}}},
        {{"type":"file","path":"m-00002-of-00002.gguf","lfs":{a}}},
        {{"type":"file","path":"Q8/b-00003-of-00003.gguf","lfs":{a}}},
        {{"type":"file","path":"Q8/b-00001-of-00003.gguf","lfs":{small}}},
        {{"type":"file","path":"Q8/b-00002-of-00003.gguf","lfs":{a}}},
        {{"type":"file","path":"Q6/b-00001-of-00003.gguf","lfs":{a}}},
        {{"type":"file","path":"MTP/mtp-m-Q8_0.gguf","lfs":{a}}},
        {{"type":"file","path":"mmproj-F16.gguf","lfs":{a}}},
        {{"type":"file","path":"Q4/imatrix_micro3.gguf","lfs":{a}}},
        {{"type":"file","path":"tiny.gguf","lfs":{small}}},
        {{"type":"file","path":"../evil.gguf","lfs":{a}}},
        {{"type":"file","path":"sub dir/evil.gguf","lfs":{a}}},
        {{"type":"file","path":"README.md","lfs":{a}}},
        {{"type":"file","path":"no-lfs.gguf"}},
        {{"type":"file","path":"gated.gguf","lfs":{{"oid":"{stars}","size":{big}}}}},
        {{"type":"file","path":"Q4/model-Q4_K_M.gguf","lfs":{a}}}
        ]"#,
        a = lfs(big),
        small = lfs(1000),
        stars = "*".repeat(64)
    );
    let Tree {
        versions,
        hidden,
        projectors,
    } = parse_tree(tree.as_bytes()).unwrap();
    assert_eq!(hidden, 1);
    let listed: Vec<_> = versions
        .iter()
        .map(|m| (m.path(), m.files().len(), m.size()))
        .collect();
    // Q6 has one part of three. The first part of Q8 is small, as when it holds only the
    // header.
    assert_eq!(
        listed,
        [
            ("Q8/b-00001-of-00003.gguf", 3, 2 * big + 1000),
            ("m-00001-of-00002.gguf", 2, 2 * big),
            ("Q4/model-Q4_K_M.gguf", 1, big),
        ]
    );
    assert_eq!(versions[2].name(), "model-Q4_K_M.gguf");
    assert_eq!(projectors.len(), 1);
    assert_eq!(projectors[0].path, "mmproj-F16.gguf");
}

#[test]
fn the_projector_comes_from_the_models_folder() {
    let file = |path: &str, size| RemoteFile {
        path: path.to_owned(),
        size,
        sha256: [0; 32],
    };
    let repo = Repo {
        id: RepoId::parse("a/b").unwrap(),
        sha: "0".repeat(40),
        license: None,
        downloads: 0,
        gated: false,
        versions: Vec::new(),
        hidden: 0,
        projectors: vec![
            file("mmproj-Q8_0.gguf", 600),
            file("mmproj-model-f16.gguf", 900),
            file("mmproj-BF16.gguf", 900),
            file("sub/mmproj-Q8_0.gguf", 600),
        ],
    };
    let at_root = Version::from(file("model-Q4_K_M.gguf", 5000));
    assert_eq!(
        repo.projector_for(&at_root).unwrap().path,
        "mmproj-model-f16.gguf"
    );
    let in_sub = Version::from(file("sub/model-Q4_K_M.gguf", 5000));
    assert_eq!(
        repo.projector_for(&in_sub).unwrap().path,
        "sub/mmproj-Q8_0.gguf"
    );
    assert!(
        repo.projector_for(&file("other/m.gguf", 5000).into())
            .is_none()
    );
}

#[test]
fn info_needs_a_commit_and_marks_gated_repositories() {
    let sha = "4af51b3542f775b0a8e4b310bfb3f17e01c306c9";
    let open = format!(r#"{{"sha":"{sha}","gated":false,"tags":["license:mit"]}}"#);
    let info = parse_info(open.as_bytes()).unwrap();
    assert!(!info.gated);
    assert_eq!(info.license.as_deref(), Some("mit"));
    let gated = format!(r#"{{"sha":"{sha}","gated":"manual"}}"#);
    assert!(parse_info(gated.as_bytes()).unwrap().gated);
    assert!(matches!(
        parse_info(br#"{"sha":"main/../../x"}"#),
        Err(HubError::Unreadable)
    ));
}

#[test]
fn names_are_checked_before_they_reach_a_url_or_a_path() {
    assert!(RepoId::parse("Qwen/Qwen3-8B-GGUF").is_some());
    for bad in [
        "", "a", "a/", "/b", "a/b/c", "../b", "a/..", "a b/c", "a/b?x=1", "a/b#c",
    ] {
        assert!(RepoId::parse(bad).is_none(), "{bad}");
    }
    assert!(file_path_ok("Q4/x.gguf"));
    assert!(!file_path_ok("x.bin"));
    assert!(!file_path_ok("C:/x.gguf"));
    assert!(!file_path_ok("a//x.gguf"));
    assert_eq!(quant("Qwen3-8B-Q4_K_M.gguf"), Some("Q4_K_M"));
    assert_eq!(quant("gpt-oss-20b-MXFP4.gguf"), Some("MXFP4"));
    assert_eq!(quant("Qwen3.8-27B-UD-IQ2_XXS.gguf"), Some("IQ2_XXS"));
    assert_eq!(quant("m-Q8_0-00001-of-00002.gguf"), Some("Q8_0"));
    assert_eq!(quant("model.gguf"), None);
    for (name, want) in [
        ("Q2_K", Some(Quality::Rough)),
        ("IQ3_XXS", Some(Quality::Rough)),
        ("Q4_K_M", Some(Quality::Balanced)),
        ("MXFP4", Some(Quality::Balanced)),
        ("Q6_K", Some(Quality::High)),
        ("Q8_0", Some(Quality::Full)),
        ("BF16", Some(Quality::Full)),
        ("Q99999999999", None),
        ("Q", None),
    ] {
        assert_eq!(quality(name), want, "{name}");
    }
    assert_eq!(encode("qwen 3 coder/ё"), "qwen%203%20coder%2F%D1%91");
}

#[test]
fn search_results_carry_size_and_kinds() {
    let json = br#"[
        {"id":"a/Big-Uncensored-GGUF","downloads":5,"likes":1,"tags":["gguf","abliterated"],
         "pipeline_tag":"image-text-to-text","gguf":{"total":27000000000,"chat_template":"x"}},
        {"id":"b/Proj-GGUF","downloads":9,"tags":["gguf","code","reasoning","base_model:Qwen/Q","base_model:quantized:Qwen/Q"],
         "gguf":{"total":26000000,"architecture":"clip"}},
        {"id":"f/Named-8B-GGUF","downloads":7,"gguf":{"total":461000000}},
        {"id":"c/Plain-GGUF","downloads":7,
         "tags":["base_model:quantized:a/one","base_model:quantized:a/two"]},
        {"id":"d/Image-GGUF","downloads":7,"pipeline_tag":"text-to-image"},
        {"id":"e/Voice-GGUF","downloads":7,"pipeline_tag":"text-to-speech"},
        {"id":"Qwen/Qwen3-Embedding-0.6B-GGUF","downloads":7},
        {"id":"g/bge-Reranker-v2-GGUF","downloads":7}
    ]"#;
    let hits = parse_search(json, PAGE).unwrap().hits;
    assert!(!parse_search(json, PAGE).unwrap().more);
    assert!(parse_search(json, 8).unwrap().more, "dropped results count");
    // Models that do not answer in text are not offered.
    assert_eq!(hits.len(), 4);
    // The size in the name wins over Hugging Face's count of one file.
    assert_eq!(hits[2].params, Some(8_000_000_000));
    assert_eq!(hits[0].params, Some(27_000_000_000));
    assert_eq!(hits[0].kinds, vec![Kind::Uncensored, Kind::Vision]);
    // A projector's count is not the model's.
    assert_eq!(hits[1].params, None);
    assert_eq!(hits[1].architecture.as_deref(), Some("clip"));
    assert_eq!(hits[1].original.as_deref(), Some("qwen/q"));
    // A merge of two is a version of neither.
    assert_eq!(hits[3].original, None);
    assert_eq!(hits[1].kinds, vec![Kind::Coding, Kind::Reasoning]);
    assert_eq!(hits[3].params, None);
    assert!(hits[3].kinds.is_empty());
}

#[test]
fn a_kind_with_several_tags_asks_once_per_tag_and_merges() {
    let query = Query {
        text: "qwen 3".into(),
        sort: Sort::Likes,
        kinds: vec![Kind::Uncensored, Kind::Vision],
        limit: PAGE,
    };
    let urls = search_urls(&query);
    assert_eq!(urls.len(), 2);
    assert!(urls.iter().all(|u| u.contains("sort=likes")
        && u.contains("search=qwen%203")
        && u.contains("&pipeline_tag=image-text-to-text")));
    assert!(urls[0].ends_with("&filter=uncensored&pipeline_tag=image-text-to-text"));
    assert!(urls[1].ends_with("&filter=abliterated&pipeline_tag=image-text-to-text"));

    let hit = |id: &str, likes: u64, kinds: Vec<Kind>| Hit {
        id: RepoId::parse(id).unwrap(),
        downloads: 0,
        likes,
        license: None,
        params: None,
        architecture: None,
        original: None,
        kinds,
        gated: false,
        created: None,
        updated: None,
    };
    let both = vec![Kind::Uncensored, Kind::Vision];
    let merged = merge(
        vec![
            hit("a/x", 1, both.clone()),
            hit("b/y", 9, both.clone()),
            hit("a/x", 1, both),
            hit("c/z", 5, vec![Kind::Uncensored]),
        ],
        &query,
    );
    let ids: Vec<String> = merged.iter().map(|h| h.id.to_string()).collect();
    assert_eq!(ids, ["b/y", "a/x"]);
}

#[test]
fn results_carry_dates_and_whether_an_account_is_needed() {
    let json = br#"[
        {"id":"a/New-GGUF","gated":"manual","createdAt":"2026-12-14T13:35:56.000Z",
         "lastModified":"2026-12-14T13:36:27.000Z"},
        {"id":"b/Old-GGUF","gated":false,"createdAt":"not a date"},
        {"id":"c/More-GGUF"}
    ]"#;
    let Found { hits, more } = parse_search(json, 2).unwrap();
    assert!(more);
    assert_eq!(hits.len(), 2, "no more than asked for");
    assert!(hits[0].gated && !hits[1].gated);
    assert_eq!(hits[0].updated, Some(1_797_255_387));
    assert!(hits[0].created.is_some_and(|c| c < 1_797_255_387));
    assert_eq!(hits[1].created, None);
}

#[test]
fn newest_asks_by_creation_and_more_results_are_capped() {
    let query = Query {
        sort: Sort::Newest,
        limit: 10_000,
        ..Query::default()
    };
    let urls = search_urls(&query);
    assert!(urls[0].contains("sort=createdAt"));
    assert!(urls[0].contains(&format!("limit={MAX_RESULTS}&")));
    assert!(urls[0].contains("expand[]=gated"));
    for sort in Sort::ALL {
        assert_eq!(Sort::from_key(sort.key()), Some(sort));
    }
    for kind in Kind::ALL {
        assert_eq!(Kind::from_key(kind.key()), Some(kind));
    }
    assert_eq!(Sort::from_key("nope"), None);
}

#[test]
fn sizes_in_names_are_read_and_versions_are_not() {
    let b = |n: f64| Some((n * 1e9) as u64);
    assert_eq!(params_in_name("Qwen3.8-27B-GGUF"), b(27.0));
    assert_eq!(params_in_name("Qwen3.5-4B-GGUF"), b(4.0));
    assert_eq!(params_in_name("Qwen3.5-0.8B-Artemis-GGUF"), b(0.8));
    assert_eq!(params_in_name("Qwen4-35B-A3B-GGUF"), b(35.0));
    assert_eq!(params_in_name("gemma-3-270m-it-GGUF"), Some(270_000_000));
    assert_eq!(params_in_name("Llama-3.1-8B-Instruct-GGUF"), b(8.0));
    assert_eq!(params_in_name("gpt-oss-20b-GGUF"), b(20.0));
    for none in [
        "Qwen3-GGUF",
        "Model-Q4_K_M",
        "Mixtral-8x7B-GGUF",
        "Phi-4-mini-GGUF",
        "x-4bit-GGUF",
        "Qwen3-Instruct-2507-GGUF",
        "huge-99999B",
    ] {
        assert_eq!(params_in_name(none), None, "{none}");
    }
}

#[test]
fn the_account_name_is_checked() {
    assert_eq!(
        parse_whoami(
            br#"{"type":"user","name":"someone-1.x","auth":{"accessToken":{"role":"read"}}}"#
        )
        .unwrap(),
        "someone-1.x"
    );
    for bad in [
        &br#"{"name":""}"#[..],
        br#"{"name":"a b"}"#,
        br#"{"name":"<script>"}"#,
        br#"{"type":"user"}"#,
        b"not json",
    ] {
        assert!(matches!(parse_whoami(bad), Err(HubError::Unreadable)));
    }
    let long = format!(r#"{{"name":"{}"}}"#, "a".repeat(NAME_MAX + 1));
    assert!(parse_whoami(long.as_bytes()).is_err());
}
