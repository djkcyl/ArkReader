use super::*;
use tokio_util::sync::CancellationToken;

#[test]
fn inverted_search_matches_substrings_fields_and_line_positions() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("search-index.bin");
    let mut builder = index::Builder::new(&path, "parser".into())?;
    let mut documents: Vec<Document> = [
        vec![
            ("阿米娅", "博士，欢迎来到罗德岛。"),
            ("博士", "阿米娅，罗德……德岛。"),
            ("", "aba bab\nABC Café 𠮷😀"),
            ("Σ", "ΟΣ"),
        ],
        vec![
            ("阿米娅", "行动开始。"),
            ("", "罗德岛\n罗德岛"),
            ("凯尔希", "博士……"),
        ],
        vec![],
    ]
    .into_iter()
    .map(|rows| Document {
        script: "script-identity".into(),
        error: None,
        lines: rows
            .into_iter()
            .enumerate()
            .map(|(i, (speaker, text))| Line {
                index: i * 7,
                line: i * 9 + 1,
                speaker: speaker.into(),
                text: text.into(),
            })
            .collect(),
    })
    .collect();
    for i in 3..96 {
        documents[1].lines.push(Line {
            index: i * 7,
            line: i * 9 + 1,
            speaker: "跨块发言人".into(),
            text: format!("跨块台词 {i}"),
        });
    }
    let titles = ["罗德岛 / 测试 / 开始", "博士 / test_2", "孤立标题"];
    for (i, document) in documents.iter().enumerate() {
        builder.add(
            format!("story-{i}"),
            format!("source-{i}"),
            titles[i].into(),
            &index::pack(document)?,
        )?;
        // A query between batches must see the completed prefix, including
        // speaker/title postings, and must be invalidated by the next append.
        let live =
            builder
                .index()
                .lookup(vec!["博士".into()], Scope::All, &CancellationToken::new())?;
        assert_eq!(live.len(), i + 1);
        assert_eq!(live[0].lines, vec![0, 1]);
        if i > 0 {
            assert!(live[1].title);
            assert_eq!(live[1].lines, vec![2]);
        } else {
            let checkpoint = builder.finish(&path)?;
            assert_eq!(checkpoint.entries().len(), 1);
            assert_eq!(checkpoint.document(0)?.lines.len(), document.lines.len());
        }
    }
    drop(builder.finish(&path)?);
    let index = index::Index::open(&path)?;
    for query in [
        "罗",
        "罗德",
        "罗德岛",
        "德岛 罗",
        "阿米娅 博士",
        "博士 阿米娅",
        "abab",
        "aba",
        "ABC",
        "CAFÉ",
        "𠮷😀",
        "𠮷",
        "ΟΣ",
        "孤立标题",
        "不存在",
        "跨块台词 32",
        "罗德岛 罗德岛",
    ] {
        let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
        for scope in [Scope::All, Scope::Text, Scope::Speaker] {
            let hits = index.lookup(words.clone(), scope, &CancellationToken::new())?;
            let live = builder
                .index()
                .lookup(words.clone(), scope, &CancellationToken::new())?;
            for (i, document) in documents.iter().enumerate() {
                let includes =
                    |text: &str| words.iter().all(|word| text.to_lowercase().contains(word));
                let expected: Vec<_> = document
                    .lines
                    .iter()
                    .enumerate()
                    .filter(|(_, line)| {
                        includes(&match scope {
                            Scope::All => format!("{} {}", line.speaker, line.text),
                            Scope::Text => line.text.clone(),
                            Scope::Speaker => line.speaker.clone(),
                        })
                    })
                    .map(|(n, _)| n as u32)
                    .collect();
                assert_eq!(hits[i].lines, expected, "{query}, story {i}");
                assert_eq!(hits[i].title, scope == Scope::All && includes(titles[i]));
                assert_eq!(live[i].lines, hits[i].lines);
                assert_eq!(live[i].title, hits[i].title);
            }
        }
    }
    let loaded = index.document(0)?;
    assert_eq!(loaded.script, "script-identity");
    assert_eq!(loaded.lines[1].index, 7);
    assert_eq!(loaded.lines[1].line, 10);
    assert_eq!(loaded.lines[2].text, documents[0].lines[2].text);
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(index
        .lookup(vec!["cancel".into()], Scope::All, &cancelled)
        .is_err());
    Ok(())
}

#[test]
fn index_preserves_failed_entries_and_rejects_incomplete_files() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("search-index.bin");
    let mut builder = index::Builder::new(&path, "parser".into())?;
    builder.add(
        "broken".into(),
        "binding".into(),
        "未完成的剧情".into(),
        &index::pack(&Document {
            error: Some("解析失败".into()),
            ..Default::default()
        })?,
    )?;
    let index = builder.finish(&path)?;
    assert_eq!(index.entries()[0].error.as_deref(), Some("解析失败"));
    let hits = index.lookup(vec!["剧情".into()], Scope::All, &CancellationToken::new())?;
    assert!(hits[0].title);
    assert!(hits[0].lines.is_empty());
    drop(index);
    let mut bytes = fs::read(&path)?;
    bytes.truncate(bytes.len() - 1);
    fs::write(&path, bytes)?;
    assert!(index::Index::open(&path).is_err());
    Ok(())
}
