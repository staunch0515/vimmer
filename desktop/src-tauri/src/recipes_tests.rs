//! "Make from…" with the sample recipes and a stand-in Python (it answers every call with
//! `reply.json`). No network, no real key.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::templates::templates_dir;
use vimmer_storyboard::generate::ENV_API_KEY;

const FAKE_PYTHON: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo run >> "$dir/runs"
sed "s/@ENV@/$ANTHROPIC_API_KEY/g" "$dir/reply.json"
"#;
const FAKE_KEY: &str = "sk-fake-test-value-000";

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rust-core/crates/vimmer-storyboard/testdata/recipes")
}

struct Fx {
    dir: PathBuf,
    studio: crate::studio::tests::Fixture,
}

impl Fx {
    fn new(name: &str, values: Value) -> Self {
        let dir = std::env::temp_dir().join(format!("vimmer-desktop-recipe-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let python = dir.join("python");
        fs::write(&python, FAKE_PYTHON).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        let reply = json!({"ok": true, "reply_json": json!({"values": values, "note": ""}).to_string(), "model": "claude-sonnet-5-5",
            "stop_reason": "end_turn", "warnings": [],
            "usage": {"input_tokens": 1000, "output_tokens": 500, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.01}});
        fs::write(dir.join("reply.json"), reply.to_string() + "\n").unwrap();
        let studio = crate::studio::tests::Fixture::new(&format!("recipe-{name}"));
        studio.studio.set_root(&studio.root.join("projects").display().to_string()).unwrap();
        Self { dir, studio }
    }

    fn env(&self) -> Env {
        let mut helper = LlmHelper::locate(Some(&self.dir.join("python"))).unwrap();
        helper.dir = self.dir.join("files");
        helper.env.set(ENV_API_KEY, FAKE_KEY);
        Env { helper: Some(helper), ffmpeg: crate::prefs::ffmpeg(), work_dir: self.dir.join("work"), key_present: true, engine: None, secret: Some(FAKE_KEY.into()) }
    }

    fn runs(&self) -> usize {
        fs::read_to_string(self.dir.join("runs")).map_or(0, |s| s.lines().count())
    }

    fn students(&self) -> ReadSources {
        let loaded = recipe::load(&samples().join("student-sample")).unwrap();
        let sources = read(&loaded, &samples().join("student-sample/samples/class-3-2.csv").display().to_string(), &self.dir.join("store"), &templates_dir(), &Tools::default(), &mut |_| {}, &|| false).unwrap();
        ReadSources { loaded, sources }
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn args(also: &[&str], items: Option<Vec<usize>>) -> MakeArgs {
    MakeArgs { read: "r".into(), items, language: None, also: also.iter().map(|s| s.to_string()).collect(), model: None, pictures: None, confirmed: true }
}

#[test]
fn the_shipped_and_imported_recipes_are_listed_and_a_bad_one_is_not_imported() {
    let fx = Fx::new("list", json!({}));
    let imported = fx.dir.join("imported");
    let shipped = shipped_dir();
    let views = list(&shipped, &imported, &templates_dir());
    let product = views.iter().find(|v| v.id == "product-page").expect("the product page recipe ships");
    assert_eq!((product.kind.as_str(), product.claude, product.see_pictures, product.imported), ("url", true, true, false));
    assert!(product.problems.is_empty(), "{:?}", product.problems);
    // Import a sample; it is listed as imported.
    let got = import(&samples().join("student-sample"), &imported, &templates_dir()).unwrap();
    assert_eq!((got.id.as_str(), got.kind.as_str(), got.pick_rows, got.imported), ("student-sample", "table", true, true));
    assert!(imported.join("student-sample/samples/class-3-2.csv").is_file());
    assert!(list(&shipped, &imported, &templates_dir()).iter().any(|v| v.id == "student-sample" && v.imported));
    // A recipe with problems is refused, and says why.
    let bad = fx.dir.join("bad");
    copy_dir(&samples().join("student-sample"), &bad).unwrap();
    let text = fs::read_to_string(bad.join("recipe.json")).unwrap().replace("\"profile\"", "\"no-such-template\"");
    fs::write(bad.join("recipe.json"), text).unwrap();
    let err = import(&bad, &imported, &templates_dir()).unwrap_err();
    assert!(err.starts_with("The recipe was not imported") && err.contains("template"), "{err}");
    for id in ["../x", "", ".hidden"] {
        assert!(find(&shipped, &imported, id).is_err());
    }
}

#[test]
fn a_table_is_read_into_items_and_the_estimate_counts_items_and_languages() {
    let fx = Fx::new("estimate", json!({}));
    let r = fx.students();
    assert_eq!(r.sources.len(), 2);
    let view = read_view("r", &r.loaded, &r.sources);
    assert_eq!(view.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["三年二班-王小明", "三年二班-李华"]);
    assert_eq!(view.language, "zh");
    let one = estimate(&r, &templates_dir(), &args(&[], Some(vec![0])), &fx.dir.join("work")).unwrap();
    assert_eq!((one.videos, one.translations.calls), (1, 0));
    assert!(one.standard.calls == 1 && one.standard.usd > 0.0);
    let all = estimate(&r, &templates_dir(), &args(&["en", "ja"], None), &fx.dir.join("work")).unwrap();
    assert_eq!(all.videos, 2);
    assert!(all.translations.calls >= 4, "{all:?}");
    assert!(estimate(&r, &templates_dir(), &args(&[], Some(vec![])), &fx.dir.join("work")).unwrap_err().contains("at least one"));
    assert_eq!(fx.runs(), 0, "an estimate sends nothing");
}

#[test]
fn each_item_and_language_becomes_a_project_with_its_photos() {
    let fx = Fx::new("make", json!({"detail_1": "那年我加入了科学社。@ENV@", "detail_2": "二", "detail_3": "三", "narration_intro": "大家好。", "narration_1": "一",
        "narration_2": "二", "narration_3": "三", "narration_quote": "做好每一件小事。", "role": "Class 3-2", "intro": "A student.", "headline_1": "Joined the science club",
        "headline_2": "Second prize", "headline_3": "Student council", "quote": "Do every small thing well.", "year_1": "2024", "year_2": "2025", "year_3": "2026"}));
    let r = fx.students();
    let mut stages = Vec::new();
    let f = run_make(&fx.env(), &fx.studio.studio, &r, &templates_dir(), &args(&["en"], Some(vec![0])), &Limits::none(), &mut |stage, item, l, _| {
        stages.push(format!("{stage}:{item}:{}", l.map(code).unwrap_or("")))
    });
    assert!(f.ok, "{f:?}");
    assert_eq!(f.projects.iter().map(|p| (p.language.as_str(), p.name.as_str())).collect::<Vec<_>>(), [("zh", "三年二班 王小明 (Chinese)"), ("en", "三年二班 王小明 (English)")]);
    assert!(stages.first().is_some_and(|s| s == "write:0:zh") && stages.last().is_some_and(|s| s == "project:0:en"), "{stages:?}");
    assert!(f.cost_usd > 0.0);
    let listed = fx.studio.studio.list();
    for p in &f.projects {
        assert!(listed.iter().any(|l| l.dir == p.dir));
        let timeline = fs::read_to_string(Path::new(&p.dir).join("timeline.json")).unwrap();
        assert!(timeline.contains("assets/rows/wang.jpg") && Path::new(&p.dir).join("assets/rows/wang.jpg").is_file(), "the photo is copied in");
        assert!(!timeline.contains(FAKE_KEY), "the key is not written anywhere");
    }
    let en = fs::read_to_string(Path::new(&f.projects[1].dir).join("timeline.json")).unwrap();
    assert!(en.contains("王小明"), "the name is kept in the translation");
}

#[test]
fn a_recipe_without_claude_makes_its_videos_without_a_helper() {
    let fx = Fx::new("free", json!({}));
    let mut r = fx.students();
    r.loaded.recipe.fill.claude = None;
    let env = Env { helper: None, ..fx.env() };
    let f = run_make(&env, &fx.studio.studio, &r, &templates_dir(), &args(&[], None), &Limits::none(), &mut |_, _, _, _| {});
    assert!(f.ok && f.projects.len() == 2, "{f:?}");
    assert_eq!((f.cost_usd, fx.runs()), (0.0, 0));
    assert!(f.problems.iter().any(|p| p.contains("the template's sample is used")));
}

#[test]
fn a_stop_ends_the_job_without_a_project() {
    let fx = Fx::new("stop", json!({}));
    let r = fx.students();
    let stop = Limits { timeout: None, cancelled: Arc::new(|| true) };
    let f = run_make(&fx.env(), &fx.studio.studio, &r, &templates_dir(), &args(&["en"], None), &stop, &mut |_, _, _, _| {});
    assert!(!f.ok && f.cancelled && f.projects.is_empty(), "{f:?}");
    assert_eq!(f.error_kind.as_deref(), Some("cancelled"));
    assert_eq!(fx.runs(), 0);
}

#[test]
fn a_page_address_is_refused_for_a_table_recipe_and_a_file_for_a_page_recipe() {
    let fx = Fx::new("inputs", json!({}));
    let students = recipe::load(&samples().join("student-sample")).unwrap();
    assert!(read(&students, "https://example.com/list.csv", &fx.dir, &templates_dir(), &Tools::default(), &mut |_| {}, &|| false).unwrap_err().contains("takes a file"));
    let rental = recipe::load(&samples().join("rental-sample")).unwrap();
    assert!(read(&rental, "/tmp/x.csv", &fx.dir, &templates_dir(), &Tools::default(), &mut |_| {}, &|| false).unwrap_err().contains("https://"));
    assert!(read(&rental, "https://elsewhere.example/1", &fx.dir, &templates_dir(), &Tools::default(), &mut |_| {}, &|| false).unwrap_err().contains("chintai.example.jp"));
}
