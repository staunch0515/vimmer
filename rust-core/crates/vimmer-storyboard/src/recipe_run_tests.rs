//! Recipes from end to end: the two sample recipes check clean, their samples match what they
//! expect, and a run with a stand-in Claude makes the row (and a translation keeps names).

use std::fs;
use std::os::unix::fs::PermissionsExt;

use serde_json::json;

use super::*;
use crate::recipe::{check, load};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn templates() -> PathBuf {
    root().join("../../../templates")
}

fn sample(name: &str) -> Loaded {
    load(&root().join("testdata/recipes").join(name)).unwrap()
}

const FAKE_PYTHON: &str = r#"#!/bin/sh
dir=$(dirname "$0")
n=$(cat "$dir/count" 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" > "$dir/count"
while [ $# -gt 0 ]; do
  if [ "$1" = "--request" ]; then cp "$2" "$dir/request-$n.json"; fi
  shift
done
cat "$dir/reply.json"
"#;

struct Fake {
    dir: PathBuf,
    helper: LlmHelper,
}

impl Fake {
    fn new(name: &str, values: Value) -> Self {
        let dir = std::env::temp_dir().join(format!("vimmer-recipe-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let python = dir.join("python");
        fs::write(&python, FAKE_PYTHON).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        let body = json!({"values": values, "note": ""}).to_string();
        let reply = json!({"ok": true, "reply_json": body, "model": "claude-sonnet-5-5", "stop_reason": "end_turn", "warnings": [],
            "usage": {"input_tokens": 1500, "output_tokens": 600, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.009}});
        fs::write(dir.join("reply.json"), reply.to_string()).unwrap();
        let mut helper = LlmHelper::locate(Some(&python)).unwrap();
        helper.dir = dir.join("helper");
        Self { dir, helper }
    }

    fn runs(&self) -> u32 {
        fs::read_to_string(self.dir.join("count")).map_or(0, |s| s.trim().parse().unwrap())
    }

    fn request(&self, n: u32) -> Value {
        serde_json::from_str(&fs::read_to_string(self.dir.join(format!("request-{n}.json"))).unwrap()).unwrap()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn the_sample_recipes_check_clean_and_match_their_samples() {
    for name in ["rental-sample", "student-sample"] {
        let l = sample(name);
        assert_eq!(check(&l, &templates()), Vec::<String>::new(), "{name}");
        let tried = try_sample(&l, &templates(), 0).unwrap();
        assert_eq!(tried.differences, Vec::<String>::new(), "{name}: {:#?}", tried.plan_lines);
        assert!(tried.cost.calls >= 1 && tried.cost.usd > 0.0, "{name}: {:?}", tried.cost);
    }
}

#[test]
fn check_names_what_is_wrong() {
    let mut l = sample("rental-sample");
    let r = &mut l.recipe;
    r.schema = "vimmer-recipe/9".into();
    r.read.fields[0].from = serde_json::from_value(json!({"css": "h1", "table": ["x"]})).unwrap();
    r.read.fields[1].from = serde_json::from_value(json!({"pattern": "(unclosed"})).unwrap();
    r.fill.direct.insert("nope".into(), json!("{{rent}}"));
    r.fill.direct.insert("catch".into(), json!("{{ghost}}"));
    r.fill.pictures.insert("rent".into(), serde_json::from_value(json!({"rest": true})).unwrap());
    r.languages.offer.push("fr".into());
    r.samples[0].input = "samples/none.html".into();
    let bad = check(&l, &templates()).join("\n");
    for want in ["schema is `vimmer-recipe/9`", "field `name`: each rule takes exactly one", "field `rent`: pattern `(unclosed`", "fill.direct: `nope` is no slot", "fill.direct.catch: `ghost` is no field", "`rent` is not a picture or clip slot", "languages.offer: `fr`", "samples[1]: samples/none.html is missing"] {
        assert!(bad.contains(want), "missing `{want}` in:\n{bad}");
    }
}

#[test]
fn without_claude_slots_the_sample_is_used_and_said() {
    let mut l = sample("student-sample");
    l.recipe.fill.claude = None;
    let bad = check(&l, &templates());
    assert!(bad.iter().any(|b| b.starts_with("these required slots are filled by nothing") && b.contains("narration_intro")), "{bad:?}");
    let tried = try_sample(&l, &templates(), 0).unwrap();
    assert_eq!(tried.cost.calls, 0, "no Claude, no cost");
}

#[test]
fn a_run_asks_claude_only_for_its_part_and_makes_the_row() {
    let l = sample("student-sample");
    let t = l.template(&templates()).unwrap();
    let sources = recipe_read::read_data(&l, &l.dir.join("samples/class-3-2.csv")).unwrap();
    let fake = Fake::new("student", json!({"detail_1": "那年我加入了科学社。", "detail_2": "我得了二等奖。", "detail_3": "我开始为同学服务。",
        "narration_intro": "大家好，我是王小明。", "narration_1": "一", "narration_2": "二", "narration_3": "三", "narration_quote": "做好每一件小事。"}));
    let work = fake.dir.join("work");
    let mut plan = RecipePlan::new(&l, t.clone(), sources[0].clone(), None, None, None, &work).unwrap();
    assert!(plan.asks_claude());
    assert_eq!((plan.language, plan.name.as_str()), (Language::Zh, "三年二班-王小明"));
    let mut lines = Vec::new();
    let (made, usage) = plan.run(Some(&fake.helper), Path::new("ffmpeg"), &work, &Limits::none(), true, &mut |l| lines.push(l.to_string())).unwrap();
    assert_eq!(fake.runs(), 1);
    // Claude saw only its slots, the facts, and the direct values as already written.
    let req = fake.request(1);
    let ids: Vec<&str> = req["slots"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert!(ids.contains(&"detail_2") && ids.contains(&"narration_quote") && !ids.contains(&"name") && !ids.contains(&"portrait"), "{ids:?}");
    assert!(req["material"].as_str().unwrap().contains("- 经历2: 市科技节二等奖"));
    assert!(req["written"].as_str().unwrap().contains("headline_2 (") && req["written"].as_str().unwrap().contains("市科技节二等奖"));
    assert!(req.get("pictures").is_none_or(|p| p.as_array().is_some_and(|a| a.is_empty())), "this recipe shows no pictures");
    let v = &made.values;
    assert_eq!((v["name"].as_str(), v["detail_2"].as_str(), v["quote_source"].as_str()), (Some("王小明"), Some("我得了二等奖。"), Some("王小明")));
    assert!(v["portrait"].as_str().unwrap().ends_with("photos/wang.jpg") && v["closing_photo"] == v["portrait"]);
    assert!(v["photo_3"].as_str().unwrap().ends_with("photos/w3.jpg"));
    assert!(usage.cost_usd > 0.0);
    // The row fills the template.
    let table_row = crate::template_batch::Row { line: 1, cells: v.clone() };
    let prepared = crate::template_batch::prepare(&t, &table_row, &l.dir).unwrap();
    t.fill(&prepared.values).unwrap();
    // A translation keeps the names.
    let tp = translate(&l, &t, v, Language::En, "claude-sonnet-5-5").unwrap();
    assert!(tp.texts() > 5);
    assert_eq!(tp.name, "三年二班-王小明-en");
    let plain = crate::product_pipeline::TranslatePlan::new(t.clone(), v, Language::En, "claude-sonnet-5-5").unwrap();
    assert_eq!(plain.texts() - tp.texts(), 2, "name and quote_source are kept");
}

#[test]
fn a_recipe_without_claude_needs_no_helper() {
    let mut l = sample("student-sample");
    l.recipe.fill.claude = None;
    let t = l.template(&templates()).unwrap();
    let s = recipe_read::read_data(&l, &l.dir.join("samples/class-3-2.csv")).unwrap().remove(1);
    let mut plan = RecipePlan::new(&l, t, s, None, None, None, &std::env::temp_dir().join("vimmer-recipe-none")).unwrap();
    assert!(!plan.asks_claude());
    assert_eq!(plan.cost().unwrap().calls, 0);
    let (made, usage) = plan.run(None, Path::new("ffmpeg"), &std::env::temp_dir().join("vimmer-recipe-none"), &Limits::none(), false, &mut |_| {}).unwrap();
    assert_eq!(usage.cost_usd, 0.0);
    assert_eq!(made.values["name"], json!("李华"));
    assert!(made.problems.iter().any(|p| p.contains("the template's sample is used")), "{:?}", made.problems);
}
