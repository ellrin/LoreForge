//! A single *.lore.json is a completed record, never an instruction to call a model.
use pc_core::draft::{
    lens::Lens,
    prompts::{self, RecordReply},
    session::{MethodNote, RecordFile},
};
use std::{collections::BTreeSet, path::Path};

pub fn parse(raw: &str, lens: &Lens) -> Result<RecordReply, String> {
    let mut v: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("JSON 格式錯誤，請檢查第 {} 行", e.line()))?;
    let extra = beyond(&mut v)?;
    lore_llm::json::validate(&v, &prompts::record_schema())
        .map_err(|_| "欄位不符合實驗記錄格式，請對照 record_schema".to_string())?;
    // The ordinary model parser repairs or drops incomplete entries. An import must
    // preserve all observations or ask the author to fix the source file first.
    let src: RecordReply = serde_json::from_value(v.clone()).map_err(|_| "實驗記錄欄位型別有誤")?;
    if src.experiments.is_empty() || src.summary.trim().is_empty() {
        return Err("請提供摘要和至少一個實驗".into());
    }
    let mut ids = BTreeSet::new();
    for (i, e) in src.experiments.iter().enumerate() {
        if e.id != format!("E{}", i + 1) || e.title.trim().is_empty() || e.result.trim().is_empty()
        {
            return Err("實驗須從 E1 依序編號並填寫標題與結果，待補請填 ?".into());
        }
        if e.mode.as_deref().is_some_and(|m| lens.mode(m).is_none()) {
            return Err("視角沒有這個模式，不確定時請填 null".into());
        }
        ids.insert(e.id.clone());
    }
    let mut captions = BTreeSet::new();
    for t in &src.tables {
        if t.caption.trim().is_empty()
            || !captions.insert(t.caption.trim())
            || t.columns.is_empty()
            || t.rows.is_empty()
            || t.rows.iter().any(|r| r.len() != t.columns.len())
            || t.from.is_empty()
            || t.from.iter().any(|id| !ids.contains(id))
        {
            return Err("請檢查表格標題、欄數與來源實驗編號".into());
        }
    }
    for (i, step) in src.timeline.iter().enumerate() {
        if step.step != i + 1 || step.what.trim().is_empty() {
            return Err("時間線請從第 1 步依序填寫".into());
        }
        ids.insert(format!("T{}", step.step));
    }
    if src
        .thoughts
        .iter()
        .any(|h| h.text.trim().is_empty() || h.about.iter().any(|id| !ids.contains(id)))
    {
        return Err("請檢查想法與對應的實驗或時間線編號".into());
    }
    let mut r = prompts::parse_record(&v.to_string(), lens)?;
    r.methods = extra.methods;
    r.conflicts.extend(extra.unknown);
    Ok(r)
}

struct Beyond {
    methods: Vec<MethodNote>,
    unknown: Vec<String>,
}

/// What a record holds beyond the schema the model answers in: `methods`, and parts a newer L-Lab adds.
/// Those are said and left out; refusing the whole file for them would stop every import until both
/// apps are updated. A lone 999 is L-Lab's mark for a result still to come: read as `?`, the record's
/// own mark, or it would be taken for a score.
fn beyond(v: &mut serde_json::Value) -> Result<Beyond, String> {
    let mut out = Beyond { methods: vec![], unknown: vec![] };
    let known = prompts::record_schema();
    if let Some(o) = v.as_object_mut() {
        if let Some(m) = o.remove("methods") {
            out.methods = serde_json::from_value(m).map_err(|_| "實驗記錄的方法欄位型別有誤")?;
        }
        let more: Vec<String> = o.keys().filter(|k| known["properties"].get(k.as_str()).is_none()).cloned().collect();
        for k in more {
            o.remove(&k);
            out.unknown.push(format!("記錄裡的「{k}」這一版 L-Paper 還不認得，沒有匯入"));
        }
    }
    let wait = |x: &mut serde_json::Value| {
        if x.as_str().is_some_and(|s| s.trim() == pc_core::draft::pending::PLACEHOLDER_NUM) {
            *x = "?".into();
        }
    };
    for e in v["experiments"].as_array_mut().into_iter().flatten() {
        if let Some(x) = e.get_mut("result") {
            wait(x);
        }
    }
    for t in v["tables"].as_array_mut().into_iter().flatten() {
        t.get_mut("rows").and_then(|r| r.as_array_mut()).into_iter().flatten().filter_map(|r| r.as_array_mut()).flatten().for_each(wait);
    }
    Ok(out)
}

pub fn read(dir: &Path, files: &[RecordFile], lens: &Lens) -> Result<Option<RecordReply>, String> {
    if !files
        .iter()
        .any(|r| r.file.to_ascii_lowercase().ends_with(".lore.json"))
    {
        return Ok(None);
    }
    let [one] = files else {
        return Err("請單獨匯入一份 .lore.json，先移除其他記錄".into());
    };
    let root = dir.join(pc_core::draft::session::RECORDS_DIR);
    let invalid = || "請重新上傳實驗記錄".to_string();
    let file = root.join(&one.file);
    if file.parent() != Some(root.as_path()) || root.is_symlink() || file.is_symlink() {
        return Err(invalid());
    }
    let raw = std::fs::read_to_string(file).map_err(|_| invalid())?;
    parse(&raw, lens).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn a_newer_record_is_read_and_999_waits() {
        let lens = Lens::builtin();
        let mut v: serde_json::Value = serde_json::from_str(include_str!("../../../docs/record-example.json")).unwrap();
        v["experiments"][1]["result"] = json!("999");
        v["tables"][0]["rows"][1][1] = json!("999");
        v["methods"] = json!([{ "title": "方法", "text": "模型: MLP\n訓練: 999", "equations": ["r = w v"] }]);
        v["hardware"] = json!({ "gpu": 2 });
        let r = parse(&v.to_string(), &lens).unwrap();
        assert_eq!((r.experiments[1].result.as_str(), r.tables[0].rows[1][1].as_str()), ("?", "?"));
        assert!(r.conflicts.iter().any(|c| c.contains("hardware")), "{:?}", r.conflicts);
        let mut s = pc_core::draft::session::Session::default();
        pc_core::draft::intake::apply_record_rerun(&mut s, r, "");
        let c = prompts::context("k", &s, "");
        assert!(c.contains("方法: 模型: MLP; 訓練: 999") && c.contains("$$r = w v$$"), "{c}");
        v["methods"] = json!("x");
        assert!(parse(&v.to_string(), &lens).is_err());
    }
    #[test]
    fn validates_before_import_without_repair_or_fallback() {
        let lens = Lens::builtin();
        let sample = include_str!("../../../docs/record-example.json");
        let r = parse(sample, &lens).unwrap();
        assert_eq!(r.tables[0].id, "R1");
        let mut pending = vec![];
        pc_core::draft::pending::from_record(&mut pending, &r.experiments, &r.tables);
        assert!(!pending.is_empty());
        for (ptr, val) in [
            ("/experiments/1/id", json!("E1")),
            ("/experiments/0/result", json!("")),
            ("/tables/0/from", json!(["E9"])),
            ("/tables/0/rows", json!([["x"]])),
            ("/thoughts/0/about", json!(["T5"])),
            ("/experiments/0/mode", json!("invalid")),
        ] {
            let mut v: serde_json::Value = serde_json::from_str(sample).unwrap();
            *v.pointer_mut(ptr).unwrap() = val;
            assert!(parse(&v.to_string(), &lens).is_err(), "{ptr}");
        }
        let dir = tempfile::tempdir().unwrap();
        let save = |file, bytes: &[u8]| {
            pc_core::draft::session::save_record_in(dir.path(), file, bytes).unwrap()
        };
        let a = save("bad.LORE.JSON", b"{}");
        let b = save("note.md", b"text");
        assert!(read(dir.path(), &[a.clone()], &lens).is_err());
        assert!(read(dir.path(), &[a, b.clone()], &lens).is_err());
        assert!(read(dir.path(), &[b], &lens).unwrap().is_none());
    }
}
