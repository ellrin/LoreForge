//! Package K: the role files `roles/<id>/role.toml` and their pictures (docs/l-council.md §4).
//!
//! Frozen: the four signatures below.

use crate::text::valid_id;
use crate::types::{Role, RoleKind, Seat};
use std::path::{Path, PathBuf};

/// The picture file names, in the order they are looked for.
const PICTURES: [&str; 4] = ["picture.png", "picture.jpg", "picture.jpeg", "picture.webp"];

/// The most characters of a role's 特點.
const TRAITS_MAX: usize = 600;

/// What a role's `[cloud]` may say (the end of the line that says it is wrong; also what the
/// server answers when a meeting is set up with a cloud that cannot be one).
pub const CLOUD_ALLOWED: &str = "model 用 haiku、sonnet、opus 這類名稱，effort 用 low、medium、high。";

/// Every role under `dir` (the `roles/` folder), by id, with `id` and `picture` filled in; and
/// one line per role that could not be read or does not validate (they are left out).
///
/// A missing `dir` is no roles and no warnings. Plain files and names that start with a dot in
/// `dir` are not roles and are passed over; every folder is either a role or a warning.
pub fn load(dir: &Path) -> (Vec<Role>, Vec<String>) {
    let mut roles = Vec::new();
    let mut warnings = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (roles, warnings),
        Err(e) => return (roles, vec![format!("讀不到角色資料夾：{e}。請檢查資料夾的權限。")]),
    };
    let mut folders: Vec<String> = Vec::new();
    for entry in entries {
        match entry {
            Ok(e) => {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.starts_with('.') && e.path().is_dir() {
                    folders.push(name);
                }
            }
            Err(e) => warnings.push(format!("角色資料夾裡有一項讀不到：{e}。")),
        }
    }
    folders.sort();
    for folder in folders {
        match read_role(dir, &folder) {
            Ok(role) => roles.push(role),
            Err(why) => warnings.push(format!("角色「{folder}」沒有載入：{why}")),
        }
    }
    (roles, warnings)
}

/// One role folder as a role, or why it cannot be used (a sentence ending in what to do).
fn read_role(dir: &Path, folder: &str) -> Result<Role, String> {
    if !valid_id(folder) {
        return Err("資料夾名稱只能用小寫英文字母、數字和 -。請改資料夾的名稱。".into());
    }
    let file = dir.join(folder).join("role.toml");
    let text = std::fs::read_to_string(&file).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "資料夾裡沒有 role.toml。請補上這個檔案。".to_string(),
        _ => format!("role.toml 讀不到（{e}）。請檢查檔案。"),
    })?;
    let mut role: Role = toml::from_str(&text).map_err(|e| format!("role.toml 讀不懂（{}）。請照其他角色的寫法修改。", e.message()))?;
    role.id = folder.to_string();
    role.name = role.name.trim().to_string();
    role.cloud.model = role.cloud.model.trim().to_string();
    role.picture = picture(dir, folder).and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
    let problems = validate(&role);
    if !problems.is_empty() {
        return Err(format!("{}請修改 role.toml。", problems.join("")));
    }
    Ok(role)
}

/// What is wrong with a role, one line each; empty = fine.
pub fn validate(role: &Role) -> Vec<String> {
    let mut out = Vec::new();
    if !valid_id(&role.id) {
        out.push(format!("代號「{}」不能用，只能用小寫英文字母、數字和 -。", role.id));
    }
    let name = role.name.trim().chars().count();
    if !(1..=4).contains(&name) {
        out.push("名稱要 1 到 4 個字。".into());
    }
    if role.web && role.kind != RoleKind::Search {
        out.push("只有搜尋人員可以上網（web）。".into());
    }
    if role.edits && role.kind != RoleKind::Echo {
        out.push("只有 echo 可以改文件（edits）。".into());
    }
    if !(0.5..=2.0).contains(&role.voice_rate) {
        out.push("語速（voice_rate）要在 0.5 到 2 之間。".into());
    }
    if role.traits.chars().count() > TRAITS_MAX {
        out.push(format!("特點（traits）最多 {TRAITS_MAX} 個字。"));
    }
    if !role.cloud.valid() {
        out.push(format!("roles/{}/role.toml 的 cloud 寫錯了：{}", role.id, CLOUD_ALLOWED));
    }
    out
}

/// The custom picture of a role (`picture.png`, `.jpg`, `.jpeg`, `.webp`), if it has one. Only
/// for a valid id, so that an id can never lead out of `dir`.
pub fn picture(dir: &Path, id: &str) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    PICTURES.iter().map(|name| dir.join(id).join(name)).find(|p| p.is_file())
}

/// The seats of a meeting: one for every role that is not an expert (id = the role's id), and
/// `expert-1`… for each `(name, field)` given, made from the expert role.
///
/// Table order: scribe, search, the experts, user, echo (roles of one kind keep the order they
/// were given in). Only the first role of kind `expert` is used as the model of the expert
/// seats; with none, there are no expert seats.
pub fn seats(roles: &[Role], experts: &[(String, String)]) -> Vec<Seat> {
    let mut out: Vec<Seat> = Vec::new();
    for kind in [RoleKind::Scribe, RoleKind::Search, RoleKind::Expert, RoleKind::User, RoleKind::Echo] {
        if kind == RoleKind::Expert {
            let Some(model) = roles.iter().find(|r| r.kind == RoleKind::Expert) else { continue };
            for (i, (name, field)) in experts.iter().enumerate() {
                out.push(Seat { id: format!("expert-{}", i + 1), role: Role { name: name.clone(), ..model.clone() }, field: field.clone(), search: crate::SearchProfile::default() });
            }
        } else {
            out.extend(roles.iter().filter(|r| r.kind == kind).map(|r| Seat { id: r.id.clone(), role: r.clone(), field: String::new(), search: crate::SearchProfile::default() }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A role folder: `role.toml` with `toml`, and the `pictures` (file names, any bytes).
    fn put(dir: &Path, id: &str, toml: &str, pictures: &[&str]) {
        let d = dir.join(id);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("role.toml"), toml).unwrap();
        for p in pictures {
            std::fs::write(d.join(p), b"x").unwrap();
        }
    }

    fn role(id: &str, kind: RoleKind, name: &str) -> Role {
        Role { id: id.into(), name: name.into(), kind, traits: String::new(), speaks_first: false, web: false, edits: false, voice: String::new(), voice_rate: 1.0, picture: None, cloud: crate::Cloud::default() }
    }

    #[test]
    fn roles_load_by_id_with_their_pictures() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "scribe", "name = \"書記\"\nkind = \"scribe\"\ntraits = \"整理重點。\"\n", &[]);
        put(d.path(), "expert", "name = \" 專家 \"\nkind = \"expert\"\nspeaks_first = true\nvoice = \"Mei\"\nvoice_rate = 1.25\n", &["picture.webp", "picture.jpg"]);
        put(d.path(), "echo", "id = \"other\"\nname = \"echo\"\nkind = \"echo\"\nedits = true\npicture = \"nope.gif\"\n", &["picture.png", "picture.jpeg"]);
        put(d.path(), "search", "name = \"搜尋\"\nkind = \"search\"\nweb = true\n", &["notes.txt"]);
        std::fs::write(d.path().join("README.md"), "not a role").unwrap();
        std::fs::create_dir_all(d.path().join(".hidden")).unwrap();

        let (roles, warnings) = load(d.path());
        assert!(warnings.is_empty(), "{warnings:?}");
        let ids: Vec<&str> = roles.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["echo", "expert", "scribe", "search"], "sorted by id, the id is the folder name");
        let pic = |id: &str| roles.iter().find(|r| r.id == id).unwrap().picture.clone();
        assert_eq!(pic("echo").as_deref(), Some("picture.png"), "png before jpeg, whatever the file says");
        assert_eq!(pic("expert").as_deref(), Some("picture.jpg"), "jpg before webp");
        assert_eq!((pic("scribe"), pic("search")), (None, None));
        let expert = roles.iter().find(|r| r.id == "expert").unwrap();
        assert_eq!((expert.name.as_str(), expert.speaks_first, expert.voice.as_str(), expert.voice_rate), ("專家", true, "Mei", 1.25));
        assert!(roles.iter().find(|r| r.id == "echo").unwrap().edits);
        assert_eq!(roles.iter().find(|r| r.id == "scribe").unwrap().voice_rate, 1.0, "the default rate");

        // the picture is found by id and only for a valid one
        assert_eq!(picture(d.path(), "expert"), Some(d.path().join("expert").join("picture.jpg")));
        assert_eq!(picture(d.path(), "scribe"), None);
        assert_eq!(picture(d.path(), "nobody"), None);
        std::fs::write(d.path().join("picture.png"), b"x").unwrap();
        assert_eq!(picture(d.path(), ".."), None);
        assert_eq!(picture(d.path(), ""), None);
        assert_eq!(picture(d.path(), "Expert"), None);
    }

    #[test]
    fn a_role_that_does_not_validate_is_left_out_and_named() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "fine", "name = \"好\"\nkind = \"user\"\n", &[]);
        put(d.path(), "long-name", "name = \"五個字的名字\"\nkind = \"expert\"\n", &[]);
        put(d.path(), "web-expert", "name = \"專家\"\nkind = \"expert\"\nweb = true\n", &[]);
        put(d.path(), "edits-scribe", "name = \"書記\"\nkind = \"scribe\"\nedits = true\n", &[]);
        put(d.path(), "fast", "name = \"快\"\nkind = \"user\"\nvoice_rate = 3.0\n", &[]);
        put(d.path(), "broken", "name = \"壞\"\nkind = [\n", &[]);
        put(d.path(), "wrong-kind", "name = \"錯\"\nkind = \"boss\"\n", &[]);
        put(d.path(), "wordy", &format!("name = \"多\"\nkind = \"user\"\ntraits = \"{}\"\n", "字".repeat(601)), &[]);
        put(d.path(), "Bad Id", "name = \"名\"\nkind = \"user\"\n", &[]);
        std::fs::create_dir_all(d.path().join("empty")).unwrap();

        let (roles, warnings) = load(d.path());
        assert_eq!(roles.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["fine"]);
        assert_eq!(warnings.len(), 9, "{warnings:#?}");
        let line = |folder: &str| warnings.iter().find(|w| w.contains(&format!("「{folder}」"))).unwrap_or_else(|| panic!("no line names {folder}: {warnings:#?}")).clone();
        assert!(line("long-name").contains("1 到 4 個字"));
        assert!(line("web-expert").contains("web"));
        assert!(line("edits-scribe").contains("edits"));
        assert!(line("fast").contains("voice_rate"));
        assert!(line("broken").contains("role.toml"));
        assert!(line("wrong-kind").contains("role.toml"));
        assert!(line("wordy").contains("600"));
        assert!(line("Bad Id").contains("小寫"));
        assert!(line("empty").contains("沒有 role.toml"));
        assert!(warnings.iter().all(|w| w.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))), "every line is Traditional Chinese");
    }

    #[test]
    fn a_role_with_several_problems_gets_one_line_each_in_validate() {
        let mut r = role("expert", RoleKind::Expert, "   ");
        r.web = true;
        r.edits = true;
        r.voice_rate = 0.2;
        r.traits = "x".repeat(601);
        assert_eq!(validate(&r).len(), 5, "{:?}", validate(&r));
        r.id = "Bad".into();
        assert_eq!(validate(&r).len(), 6);
        let mut ok = role("echo", RoleKind::Echo, "echo");
        ok.edits = true;
        ok.voice_rate = 2.0;
        ok.traits = "字".repeat(600);
        assert!(validate(&ok).is_empty());
        ok.voice_rate = f64::NAN;
        assert_eq!(validate(&ok).len(), 1, "NaN is not a rate");
        // four characters count as four, not as bytes
        assert!(validate(&role("a", RoleKind::User, "四個中文")).is_empty());
        assert_eq!(validate(&role("a", RoleKind::User, "五個中文字")).len(), 1);
    }

    #[test]
    fn a_role_without_a_cloud_table_gets_hydrogen_medium() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "expert", "name = \"專家\"\nkind = \"expert\"\n", &[]);
        // a table with one key: the other key is the default
        put(d.path(), "scribe", "name = \"書記\"\nkind = \"scribe\"\n\n[cloud]\nmodel = \"haiku\"\n", &[]);
        put(d.path(), "search", "name = \"搜尋\"\nkind = \"search\"\nweb = true\n\n[cloud]\neffort = \"low\"\n", &[]);
        put(d.path(), "user", "name = \"使用者\"\nkind = \"user\"\n\n[cloud]\n", &[]);
        let (roles, warnings) = load(d.path());
        assert!(warnings.is_empty(), "{warnings:?}");
        let cloud = |id: &str| roles.iter().find(|r| r.id == id).unwrap().cloud.clone();
        assert_eq!(cloud("expert"), crate::Cloud { model: "agy:gemini-4-hydrogen-medium".into(), effort: "medium".into() });
        assert_eq!(cloud("expert"), crate::Cloud::default());
        assert_eq!(cloud("scribe"), crate::Cloud { model: "haiku".into(), effort: "medium".into() }, "no effort: inherit medium");
        assert_eq!(cloud("search"), crate::Cloud { model: "agy:gemini-4-hydrogen-medium".into(), effort: "low".into() }, "no model: inherit Hydrogen");
        assert_eq!(cloud("user"), crate::Cloud::default(), "an empty table is the default");
    }

    #[test]
    fn a_role_s_cloud_is_read() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "expert", "name = \"專家\"\nkind = \"expert\"\n\n[cloud]\nmodel = \"opus\"\neffort = \"medium\"\n", &[]);
        put(d.path(), "scribe", "name = \"書記\"\nkind = \"scribe\"\n\n[cloud]\nmodel = \" claude-haiku-4.5 \"\neffort = \"low\"\n", &[]);
        let (roles, warnings) = load(d.path());
        assert!(warnings.is_empty(), "{warnings:?}");
        let cloud = |id: &str| roles.iter().find(|r| r.id == id).unwrap().cloud.clone();
        assert_eq!(cloud("expert"), crate::Cloud { model: "opus".into(), effort: "medium".into() });
        assert_eq!(cloud("scribe").model, "claude-haiku-4.5", "the model name is trimmed");
        assert_eq!(cloud("scribe").model_ref(), "claude:claude-haiku-4.5");

        // an expert seat made from the role has the role's cloud; the others keep their own
        let seats = seats(&roles, &[("熱傳".to_string(), "熱傳".to_string())]);
        let of = |id: &str| seats.iter().find(|s| s.id == id).unwrap().role.cloud.clone();
        assert_eq!(of("expert-1"), crate::Cloud { model: "opus".into(), effort: "medium".into() });
        assert_eq!(of("scribe").effort, "low");

        // it is part of the role as the page gets it, and of the meeting file
        let expert = roles.iter().find(|r| r.id == "expert").unwrap();
        assert_eq!(serde_json::to_value(expert).unwrap()["cloud"], serde_json::json!({"model": "opus", "effort": "medium"}));
        let meeting = crate::Meeting { seats, ..crate::sample::meeting() };
        let data = tempfile::tempdir().unwrap();
        let store = crate::store::FileStore::open(data.path());
        crate::Store::create(&store, &meeting).unwrap();
        let on_disk = std::fs::read_to_string(data.path().join("meetings").join(&meeting.id).join("meeting.toml")).unwrap();
        assert!(on_disk.contains("model = \"opus\"") && on_disk.contains("effort = \"medium\""), "{on_disk}");
        assert_eq!(crate::Store::meeting(&store, &meeting.id).unwrap(), meeting, "and it reads back as it was");
    }

    #[test]
    fn a_cloud_that_is_not_a_model_name_or_effort_is_reported() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "fine", "name = \"好\"\nkind = \"user\"\n\n[cloud]\nmodel = \"opus\"\neffort = \"low\"\n", &[]);
        put(d.path(), "bad-effort", "name = \"一\"\nkind = \"expert\"\n\n[cloud]\neffort = \"extreme\"\n", &[]);
        put(d.path(), "upper-effort", "name = \"二\"\nkind = \"expert\"\n\n[cloud]\neffort = \"High\"\n", &[]);
        put(d.path(), "spaced-model", "name = \"三\"\nkind = \"expert\"\n\n[cloud]\nmodel = \"my model\"\n", &[]);
        put(d.path(), "colon-model", "name = \"四\"\nkind = \"expert\"\n\n[cloud]\nmodel = \"other:opus\"\n", &[]);
        put(d.path(), "empty-model", "name = \"五\"\nkind = \"expert\"\n\n[cloud]\nmodel = \"  \"\n", &[]);
        put(d.path(), "wrong-type", "name = \"六\"\nkind = \"expert\"\n\n[cloud]\nmodel = 3\n", &[]);
        let (roles, warnings) = load(d.path());
        assert_eq!(roles.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["fine"], "a role with a wrong cloud is left out");
        assert_eq!(warnings.len(), 6, "{warnings:#?}");
        let line = |folder: &str| warnings.iter().find(|w| w.contains(&format!("「{folder}」"))).unwrap_or_else(|| panic!("no line names {folder}: {warnings:#?}")).clone();
        for folder in ["bad-effort", "upper-effort", "spaced-model", "colon-model", "empty-model"] {
            let w = line(folder);
            assert!(w.contains(&format!("roles/{folder}/role.toml")) && w.contains("cloud 寫錯了"), "{w}");
            assert!(w.contains("haiku、sonnet、opus") && w.contains("low、medium、high"), "the line says what to write: {w}");
        }
        assert!(line("wrong-type").contains("role.toml"), "a value of the wrong type is a role.toml that cannot be read");
        assert!(warnings.iter().all(|w| w.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))));

        // validate says it too, once, next to the other problems
        let mut r = role("expert", RoleKind::Expert, "專家");
        r.cloud.effort = "max".into();
        assert_eq!(validate(&r).len(), 1);
        r.web = true;
        assert_eq!(validate(&r).len(), 2);
    }

    #[test]
    fn the_example_roles_still_load_and_the_expert_shows_the_cloud_option() {
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreCouncil/roles");
        let (roles, warnings) = load(&example);
        assert!(warnings.is_empty(), "{warnings:?}");
        let ids: Vec<&str> = roles.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["echo", "expert", "scribe", "search", "user"]);
        for role in &roles {
            let expected = if role.id == "expert" {
                crate::Cloud { model: "sonnet".into(), effort: "high".into() }
            } else {
                crate::Cloud::default()
            };
            assert_eq!(role.cloud, expected, "{}", role.id);
        }
        let text = |id: &str| std::fs::read_to_string(example.join(id).join("role.toml")).unwrap();
        let expert = text("expert");
        assert!(expert.contains("[cloud]") && expert.contains("model = \"sonnet\"") && expert.contains("effort = \"high\""), "{expert}");
        for id in ["echo", "scribe", "search", "user"] {
            assert!(!text(id).contains("[cloud]"), "{id}: only the expert example shows the option");
        }
    }

    #[test]
    fn a_missing_folder_is_no_roles() {
        let d = tempfile::tempdir().unwrap();
        let (roles, warnings) = load(&d.path().join("roles"));
        assert!(roles.is_empty() && warnings.is_empty());
        std::fs::create_dir_all(d.path().join("roles")).unwrap();
        let (roles, warnings) = load(&d.path().join("roles"));
        assert!(roles.is_empty() && warnings.is_empty());
    }

    #[test]
    fn seats_are_in_table_order_with_numbered_experts() {
        // the roles are given in the wrong order on purpose
        let mut roles = crate::sample::roles();
        roles.reverse();
        let given = vec![("微氣候".to_string(), "都市微氣候".to_string()), ("植物".to_string(), "植物生理".to_string())];
        let seats = seats(&roles, &given);
        let ids: Vec<&str> = seats.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["scribe", "search", "expert-1", "expert-2", "user", "echo"]);
        let kinds: Vec<RoleKind> = seats.iter().map(|s| s.role.kind).collect();
        assert_eq!(kinds, [RoleKind::Scribe, RoleKind::Search, RoleKind::Expert, RoleKind::Expert, RoleKind::User, RoleKind::Echo]);
        assert_eq!((seats[2].role.name.as_str(), seats[2].field.as_str()), ("微氣候", "都市微氣候"));
        assert_eq!((seats[3].role.name.as_str(), seats[3].field.as_str()), ("植物", "植物生理"));
        let model = roles.iter().find(|r| r.kind == RoleKind::Expert).unwrap();
        assert_eq!(seats[2].role.traits, model.traits, "an expert seat keeps what the expert role says");
        assert_eq!(seats[2].role.id, model.id);
        assert_eq!((seats[0].role.name.as_str(), seats[0].field.as_str()), ("書記", ""));
        assert_eq!(seats[5].role, *roles.iter().find(|r| r.kind == RoleKind::Echo).unwrap());

        // no expert role: no expert seats; no experts given: none either
        let no_expert: Vec<Role> = roles.iter().filter(|r| r.kind != RoleKind::Expert).cloned().collect();
        assert_eq!(super::seats(&no_expert, &given).len(), 4);
        assert_eq!(super::seats(&roles, &[]).len(), 4);
        assert!(super::seats(&[], &given).is_empty());
        // two roles of one kind both sit, in the order given; a second expert role is not a model
        let more = vec![role("b-scribe", RoleKind::Scribe, "乙"), role("a-scribe", RoleKind::Scribe, "甲"), role("x1", RoleKind::Expert, "一"), role("x2", RoleKind::Expert, "二")];
        let ids: Vec<String> = super::seats(&more, &given).into_iter().map(|s| s.id).collect();
        assert_eq!(ids, ["b-scribe", "a-scribe", "expert-1", "expert-2"]);
    }
}
