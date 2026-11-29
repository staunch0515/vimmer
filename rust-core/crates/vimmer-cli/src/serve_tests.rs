//! The service with the sample recipes, rows sent in the request, and a stand-in renderer (it
//! writes a small file). No network, no Claude.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use super::*;

const TOKEN: &str = "test-token-0123456789abcdef";
const FAKE_RENDER: &str = "#!/bin/sh\n# timeline -o out\nprintf 'fake mp4' > \"$3\"\n";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize().unwrap()
}

struct Fx {
    dir: PathBuf,
    svc: Arc<Service>,
}

impl Fx {
    /// The service over a copy of the sample recipes; `free`: the student recipe without its
    /// Claude part.
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("vimmer-serve-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("recipes")).unwrap();
        let samples = root().join("vimmer-storyboard/testdata/recipes");
        for r in ["student-sample", "rental-sample"] {
            copy(&samples.join(r), &dir.join("recipes").join(r));
        }
        // A free copy of the student recipe.
        let mut v: Value = serde_json::from_str(&fs::read_to_string(dir.join("recipes/student-sample/recipe.json")).unwrap()).unwrap();
        v["id"] = json!("student-free");
        v["fill"].as_object_mut().unwrap().remove("claude");
        for k in ["narration_intro", "narration_1", "narration_2", "narration_3", "narration_quote"] {
            v["fill"]["direct"][k] = json!("{{intro}}");
        }
        v["fill"]["direct"]["detail_*"] = json!("{{intro}}");
        copy(&dir.join("recipes/student-sample"), &dir.join("recipes/student-free"));
        fs::write(dir.join("recipes/student-free/recipe.json"), v.to_string()).unwrap();
        let renderer = dir.join("render.sh");
        fs::write(&renderer, FAKE_RENDER).unwrap();
        fs::set_permissions(&renderer, fs::Permissions::from_mode(0o755)).unwrap();
        let config = Config {
            dir: dir.join("service"),
            token: TOKEN.into(),
            templates: root().join("../../templates").canonicalize().unwrap(),
            recipes: dir.join("recipes"),
            llm_python: None,
            render_args: Vec::new(),
            renderer,
            tools: Tools::default(),
        };
        fs::create_dir_all(config.dir.join("jobs")).unwrap();
        Self { svc: Service::new(config), dir }
    }

    fn call(&self, method: &str, path: &str, body: Value) -> Reply {
        route(&self.svc, method, path, Some(TOKEN), body.to_string().as_bytes())
    }

    fn start_worker(&self) {
        let w = self.svc.clone();
        std::thread::spawn(move || w.work());
    }

    fn wait(&self, id: &str) -> Job {
        let start = Instant::now();
        loop {
            let job = self.svc.state.lock().unwrap().jobs.get(id).cloned().unwrap();
            if FINISHED.contains(&job.status.as_str()) {
                return job;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "job {id} did not finish: {job:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let name = e.file_name();
        if name.to_string_lossy().starts_with("._") {
            continue;
        }
        if e.path().is_dir() {
            copy(&e.path(), &to.join(&name));
        } else {
            fs::copy(e.path(), to.join(&name)).unwrap();
        }
    }
}

fn photos() -> PathBuf {
    root().join("vimmer-storyboard/testdata/recipes/student-sample/samples/photos")
}

fn rows() -> Value {
    let p = photos();
    json!([
        {"姓名": "王小明", "班级": "三年二班", "照片": p.join("wang.jpg"), "活动照片1": p.join("w1.jpg"), "活动照片2": p.join("w2.jpg"), "活动照片3": p.join("w3.jpg"),
         "年份1": "2024", "经历1": "加入科学社", "年份2": 2025, "经历2": "市科技节二等奖", "年份3": "2026", "经历3": "担任学生会干部", "自我介绍": "喜欢物理和篮球。", "座右铭": "做好每一件小事。"},
        {"姓名": "李华", "班级": "三年二班", "照片": p.join("li.jpg"), "活动照片1": p.join("li.jpg"), "活动照片2": p.join("li.jpg"), "活动照片3": p.join("li.jpg"),
         "年份1": "2025", "经历1": "参加合唱团", "年份2": "2025", "经历2": "校歌会独唱", "年份3": "2026", "经历3": "合唱团团长", "自我介绍": "喜欢唱歌。", "座右铭": "坚持就是胜利"}
    ])
}

#[test]
fn the_token_is_asked_for_everything_but_health() {
    let fx = Fx::new("auth");
    assert_eq!(route(&fx.svc, "GET", "/v1/health", None, b"").status, 200);
    for (m, p) in [("GET", "/v1/recipes"), ("GET", "/v1/jobs"), ("POST", "/v1/jobs"), ("GET", "/v1/jobs/x")] {
        assert_eq!(route(&fx.svc, m, p, None, b"{}").status, 401, "{m} {p}");
        assert_eq!(route(&fx.svc, m, p, Some("wrong-token-0000000000"), b"{}").status, 401);
    }
    let r = fx.call("GET", "/v1/recipes", Value::Null);
    assert_eq!(r.status, 200);
    let list = r.body["recipes"].as_array().unwrap();
    let student = list.iter().find(|x| x["id"] == "student-free").unwrap();
    assert_eq!((student["input"].as_str(), student["claude"].as_bool()), (Some("table"), Some(false)));
    assert!(student["fields"].as_array().unwrap().iter().any(|f| f["id"] == "name" && f["columns"][0] == "姓名"), "callers see which columns to send");
    assert_eq!(fx.call("GET", "/v1/nothing", Value::Null).status, 404);
}

#[test]
fn a_bad_request_is_refused_before_it_is_queued() {
    let fx = Fx::new("bad");
    let refused = |body: Value| {
        let r = fx.call("POST", "/v1/jobs", body);
        assert_eq!(r.status, 400, "{:?}", r.body);
        r.body["error"].as_str().unwrap().to_string()
    };
    assert!(refused(json!({"recipe": "student-free"})).contains("exactly one of"));
    assert!(refused(json!({"recipe": "student-free", "rows": [], "file": "/x"})).contains("exactly one of"));
    assert!(refused(json!({"recipe": "student-free", "url": "https://x.example/"})).contains("takes a `file` or `rows`"));
    assert!(refused(json!({"recipe": "rental-sample", "rows": [{}]})).contains("takes a `url`"));
    assert!(refused(json!({"recipe": "rental-sample", "url": "https://elsewhere.example/1"})).contains("chintai.example.jp"));
    assert!(refused(json!({"recipe": "student-free", "file": "relative.csv"})).contains("full path"));
    assert!(refused(json!({"recipe": "student-free", "rows": [{}], "also": ["fr"]})).contains("zh, ja or en"));
    assert!(refused(json!({"recipe": "student-free", "rows": [{}], "colour": "red"})).contains("unknown field `colour`"));
    assert!(refused(json!({"recipe": "../etc", "rows": [{}]})).contains("not a recipe id"));
    assert!(refused(json!({"recipe": "nope", "rows": [{}]})).contains("no recipe"));
    assert_eq!(fx.call("POST", "/v1/jobs", Value::Null).status, 400);
    assert!(fx.svc.state.lock().unwrap().jobs.is_empty());
}

#[test]
fn a_free_job_makes_a_video_per_row_and_serves_it() {
    let fx = Fx::new("free");
    fx.start_worker();
    let r = fx.call("POST", "/v1/jobs", json!({"recipe": "student-free", "rows": rows()}));
    assert_eq!(r.status, 202, "{:?}", r.body);
    let id = r.body["id"].as_str().unwrap().to_string();
    let job = fx.wait(&id);
    assert_eq!(job.status, "done", "{job:?}");
    assert_eq!(job.cost_usd, 0.0);
    assert_eq!(job.estimate.as_ref().unwrap()["usd"], json!(0.0));
    let names: Vec<&str> = job.videos.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["三年二班-王小明", "三年二班-李华"]);
    let v = &job.videos[0];
    assert!(v.timeline.starts_with("videos/") && v.video.as_deref().is_some_and(|f| f.ends_with(".mp4")));
    let timeline = fs::read_to_string(fx.svc.job_dir(&id).join(&v.timeline)).unwrap();
    assert!(timeline.contains("王小明") && timeline.contains("assets/rows/wang.jpg"));
    // The video is served; nothing outside the job's videos/ is.
    let file = route(&fx.svc, "GET", &format!("/v1/jobs/{id}/files/{}", v.video.as_ref().unwrap()), Some(TOKEN), b"");
    assert_eq!(file.status, 200);
    assert_eq!(fs::read_to_string(file.file.unwrap()).unwrap(), "fake mp4");
    for bad in ["job.json", "../token", "videos/../job.json"] {
        assert_ne!(route(&fx.svc, "GET", &format!("/v1/jobs/{id}/files/{bad}"), Some(TOKEN), b"").status, 200, "{bad}");
    }
    // The job as callers see it, and in the list.
    let got = fx.call("GET", &format!("/v1/jobs/{id}"), Value::Null);
    assert_eq!(got.body["status"], "done");
    assert_eq!(fx.call("GET", "/v1/jobs", Value::Null).body["jobs"][0]["id"], json!(id));
    // Kept: a new service lists it again.
    let again = Service::new(fx.svc.config.clone());
    assert_eq!(again.state.lock().unwrap().jobs.get(&id).map(|j| j.status.clone()), Some("done".into()));
}

#[test]
fn claude_is_used_only_within_max_usd_and_an_estimate_spends_nothing() {
    let fx = Fx::new("budget");
    fx.start_worker();
    let one = json!([rows()[0].clone()]);
    // An estimate: read, priced, stopped.
    let id = fx.call("POST", "/v1/jobs", json!({"recipe": "student-sample", "rows": one, "estimate_only": true, "also": ["en"]})).body["id"].as_str().unwrap().to_string();
    let job = fx.wait(&id);
    assert_eq!(job.status, "done");
    let e = job.estimate.unwrap();
    assert!(e["usd"].as_f64().unwrap() > 0.0 && e["videos"] == json!(2), "{e}");
    assert!(job.videos.is_empty());
    // Without max_usd, or under the estimate: refused before anything is sent.
    let id = fx.call("POST", "/v1/jobs", json!({"recipe": "student-sample", "rows": one})).body["id"].as_str().unwrap().to_string();
    let job = fx.wait(&id);
    assert_eq!((job.status.as_str(), job.error_kind.as_deref()), ("failed", Some("budget")));
    assert!(job.error.unwrap().contains("send max_usd"));
    let id = fx.call("POST", "/v1/jobs", json!({"recipe": "student-sample", "rows": one, "max_usd": 0.001})).body["id"].as_str().unwrap().to_string();
    let job = fx.wait(&id);
    assert!(job.error.unwrap().contains("over max_usd"), "nothing sent");
    assert_eq!(job.cost_usd, 0.0);
}

#[test]
fn a_queued_job_can_be_cancelled_and_a_running_one_is_failed_after_a_restart() {
    let fx = Fx::new("cancel");
    // No worker: the job stays queued.
    let id = fx.call("POST", "/v1/jobs", json!({"recipe": "student-free", "rows": rows()})).body["id"].as_str().unwrap().to_string();
    let r = fx.call("DELETE", &format!("/v1/jobs/{id}"), Value::Null);
    assert_eq!(r.body["status"], "cancelled");
    assert!(fx.svc.state.lock().unwrap().queue.is_empty());
    assert_eq!(fx.call("DELETE", "/v1/jobs/nope", Value::Null).status, 404);
    // A job left "rendering" by a stopped service.
    let other = fx.call("POST", "/v1/jobs", json!({"recipe": "student-free", "rows": rows()})).body["id"].as_str().unwrap().to_string();
    fx.svc.update(&other, |j| j.status = "rendering".into());
    let again = Service::new(fx.svc.config.clone());
    let j = again.state.lock().unwrap().jobs.get(&other).cloned().unwrap();
    assert_eq!(j.status, "failed");
    assert!(j.error.unwrap().contains("stopped"));
}

#[test]
fn percent_escapes_in_file_names_are_read() {
    assert_eq!(percent_decode("%E4%B8%89a%20b"), "三a b");
    assert_eq!(percent_decode("100%"), "100%");
}
