//! Free stock pictures and clips (Pexels, Pixabay): the requests, their answers in one shape,
//! which file to download, and the credit. Nothing here touches the network; the desktop app
//! sends the requests (`desktop/src-tauri/src/stock.rs`).
//!
//! The providers' terms, which the app follows:
//! - **Pexels** (<https://www.pexels.com/api/documentation/>): show a prominent link to Pexels
//!   where results are shown, credit the photographer when possible ("Photo by … on Pexels",
//!   [`credit`]); 200 requests an hour by default. The key goes in the `Authorization` header.
//! - **Pixabay** (<https://pixabay.com/api/docs/>): show where results come from; cache requests
//!   for 24 hours; result URLs are for showing results only, so a file that is used is downloaded
//!   first. The key is a query parameter. Without full API access, a picture's largest file is
//!   1280 px (`largeImageURL`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A stock library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Pexels,
    Pixabay,
}

impl Provider {
    pub const ALL: [Provider; 2] = [Provider::Pexels, Provider::Pixabay];
    /// Its name, as credits say it.
    pub fn name(self) -> &'static str {
        match self {
            Provider::Pexels => "Pexels",
            Provider::Pixabay => "Pixabay",
        }
    }
    /// The environment variable that holds its API key.
    pub fn key_var(self) -> &'static str {
        match self {
            Provider::Pexels => "PEXELS_API_KEY",
            Provider::Pixabay => "PIXABAY_API_KEY",
        }
    }
    /// Its home page (the link shown with results).
    pub fn home(self) -> &'static str {
        match self {
            Provider::Pexels => "https://www.pexels.com",
            Provider::Pixabay => "https://pixabay.com",
        }
    }
}

/// Pictures or clips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StockKind {
    Image,
    Video,
}

/// The shape wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    Landscape,
    Portrait,
    Square,
}

/// One search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockQuery {
    pub provider: Provider,
    pub kind: StockKind,
    pub text: String,
    #[serde(default)]
    pub orientation: Option<Orientation>,
    #[serde(default = "first_page")]
    pub page: u32,
}

fn first_page() -> u32 {
    1
}

/// Results asked for at once.
pub const PER_PAGE: u32 = 30;
/// The longest search text (Pixabay's limit).
pub const MAX_TEXT: usize = 100;

/// An HTTP GET: its URL and headers. The key is in one of them, so a request is never logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// `s` percent-encoded for a URL query (unreserved characters kept, UTF-8 bytes encoded).
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The language to search in, from the text: kana is Japanese, other CJK is Chinese, else
/// English. Both libraries match words in that language (`ja`, `zh`, `en`).
pub fn language_of(text: &str) -> &'static str {
    let kana = text.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c));
    let han = text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    if kana {
        "ja"
    } else if han {
        "zh"
    } else {
        "en"
    }
}

/// The request for `q` with `key`.
pub fn request(q: &StockQuery, key: &str) -> Request {
    let text: String = q.text.trim().chars().take(MAX_TEXT).collect();
    let lang = language_of(&text);
    let page = q.page.max(1);
    match q.provider {
        Provider::Pexels => {
            let path = match q.kind {
                StockKind::Image => "https://api.pexels.com/v1/search",
                StockKind::Video => "https://api.pexels.com/v1/videos/search",
            };
            let locale = match lang {
                "ja" => "ja-JP",
                "zh" => "zh-CN",
                _ => "en-US",
            };
            let mut url = format!("{path}?query={}&per_page={PER_PAGE}&page={page}&locale={locale}", encode(&text));
            if let Some(o) = q.orientation {
                url.push_str(match o {
                    Orientation::Landscape => "&orientation=landscape",
                    Orientation::Portrait => "&orientation=portrait",
                    Orientation::Square => "&orientation=square",
                });
            }
            Request { url, headers: vec![("Authorization".into(), key.to_string())] }
        }
        Provider::Pixabay => {
            let path = match q.kind {
                StockKind::Image => "https://pixabay.com/api/",
                StockKind::Video => "https://pixabay.com/api/videos/",
            };
            let mut url = format!("{path}?key={}&q={}&lang={lang}&per_page={PER_PAGE}&page={page}&safesearch=true", encode(key), encode(&text));
            if q.kind == StockKind::Image {
                url.push_str("&image_type=photo");
                match q.orientation {
                    Some(Orientation::Landscape) => url.push_str("&orientation=horizontal"),
                    Some(Orientation::Portrait) => url.push_str("&orientation=vertical"),
                    _ => {}
                }
            }
            Request { url, headers: Vec::new() }
        }
    }
}

/// A picture or clip found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockItem {
    pub provider: Provider,
    pub kind: StockKind,
    /// The library's id.
    pub id: String,
    /// The full size (the downloaded file may be smaller).
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub duration_s: Option<f64>,
    /// A small picture for the results grid (shown, never kept).
    pub thumb: String,
    /// The file downloaded when it is used.
    pub download: String,
    /// The downloaded file's size (it may be scaled down from the full size).
    pub download_width: u32,
    pub download_height: u32,
    /// The file's extension, from the download's.
    pub ext: String,
    /// Who made it, and their page.
    pub author: String,
    pub author_url: String,
    /// The item's page on the library.
    pub page_url: String,
    /// A description (Pexels' alt text, Pixabay's tags).
    pub alt: String,
}

/// A page of results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockPage {
    pub items: Vec<StockItem>,
    pub total: u64,
    /// There is a page after this one.
    pub more: bool,
}

/// The longest side a downloaded file needs: a 4K frame's.
pub const MAX_SIDE: u32 = 3840;

fn s(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn n(v: &Value) -> u32 {
    v.as_u64().unwrap_or(0).min(u32::MAX as u64) as u32
}

/// The extension of a URL's file (`jpg` when it says nothing usable).
fn ext_of(url: &str, fallback: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let name = path.rsplit('/').next().unwrap_or("");
    match name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()) {
        Some(e) if matches!(e.as_str(), "jpg" | "jpeg" | "png" | "webp" | "mp4" | "mov" | "webm") => if e == "jpeg" { "jpg".into() } else { e },
        _ => fallback.into(),
    }
}

/// Whether `w`×`h` has the orientation `o` (square: within 10 %).
pub fn has_orientation(w: u32, h: u32, o: Orientation) -> bool {
    let (w, h) = (w as f64, h as f64);
    if w <= 0.0 || h <= 0.0 {
        return true;
    }
    let r = w / h;
    match o {
        Orientation::Landscape => r > 1.1,
        Orientation::Portrait => r < 0.9,
        Orientation::Square => (0.9..=1.1).contains(&r),
    }
}

/// The answer to `q` (`body`, the response's JSON) as a page.
pub fn parse(q: &StockQuery, body: &str) -> Result<StockPage, String> {
    let v: Value = serde_json::from_str(body).map_err(|_| format!("{} gave an answer that is not JSON", q.provider.name()))?;
    let mut items = Vec::new();
    let total;
    let more;
    match q.provider {
        Provider::Pexels => {
            total = v["total_results"].as_u64().unwrap_or(0);
            more = v["next_page"].as_str().is_some_and(|x| !x.is_empty());
            let list = match q.kind {
                StockKind::Image => &v["photos"],
                StockKind::Video => &v["videos"],
            };
            for p in list.as_array().into_iter().flatten() {
                let (w, h) = (n(&p["width"]), n(&p["height"]));
                match q.kind {
                    StockKind::Image => {
                        let original = s(&p["src"]["original"]);
                        if original.is_empty() {
                            continue;
                        }
                        // The original, scaled down on Pexels' side when larger than needed.
                        let (dw, dh) = fit(w, h, MAX_SIDE);
                        let download = if (dw, dh) == (w, h) { original.clone() } else { format!("{original}?auto=compress&cs=tinysrgb&w={dw}&h={dh}&fit=crop") };
                        items.push(StockItem {
                            provider: q.provider,
                            kind: q.kind,
                            id: s(&p["id"]),
                            width: w,
                            height: h,
                            duration_s: None,
                            thumb: [&p["src"]["medium"], &p["src"]["small"], &p["src"]["tiny"]].iter().map(|x| s(x)).find(|x| !x.is_empty()).unwrap_or_default(),
                            ext: ext_of(&original, "jpg"),
                            download,
                            download_width: dw,
                            download_height: dh,
                            author: s(&p["photographer"]),
                            author_url: s(&p["photographer_url"]),
                            page_url: s(&p["url"]),
                            alt: s(&p["alt"]),
                        });
                    }
                    StockKind::Video => {
                        // The largest MP4 that fits a 4K frame.
                        let best = p["video_files"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|f| f["file_type"] == "video/mp4" && n(&f["width"]) > 0 && n(&f["width"]).max(n(&f["height"])) <= MAX_SIDE)
                            .max_by_key(|f| n(&f["width"]) as u64 * n(&f["height"]) as u64);
                        let Some(f) = best else { continue };
                        items.push(StockItem {
                            provider: q.provider,
                            kind: q.kind,
                            id: s(&p["id"]),
                            width: w,
                            height: h,
                            duration_s: p["duration"].as_f64(),
                            thumb: s(&p["image"]),
                            download: s(&f["link"]),
                            download_width: n(&f["width"]),
                            download_height: n(&f["height"]),
                            ext: "mp4".into(),
                            author: s(&p["user"]["name"]),
                            author_url: s(&p["user"]["url"]),
                            page_url: s(&p["url"]),
                            alt: String::new(),
                        });
                    }
                }
            }
        }
        Provider::Pixabay => {
            total = v["totalHits"].as_u64().unwrap_or(0);
            more = (q.page.max(1) as u64) * (PER_PAGE as u64) < total;
            for p in v["hits"].as_array().into_iter().flatten() {
                let author = s(&p["user"]);
                let author_url = format!("https://pixabay.com/users/{}-{}/", author, s(&p["user_id"]));
                match q.kind {
                    StockKind::Image => {
                        // The largest the key may download: full HD, else 1280 px.
                        let (url, side) = if !s(&p["fullHDURL"]).is_empty() { (s(&p["fullHDURL"]), 1920) } else { (s(&p["largeImageURL"]), 1280) };
                        if url.is_empty() {
                            continue;
                        }
                        let (w, h) = (n(&p["imageWidth"]), n(&p["imageHeight"]));
                        let (dw, dh) = fit(w, h, side);
                        items.push(StockItem {
                            provider: q.provider,
                            kind: q.kind,
                            id: s(&p["id"]),
                            width: w,
                            height: h,
                            duration_s: None,
                            thumb: [s(&p["webformatURL"]), s(&p["previewURL"])].into_iter().find(|x| !x.is_empty()).unwrap_or_default(),
                            ext: ext_of(&url, "jpg"),
                            download: url,
                            download_width: dw,
                            download_height: dh,
                            author,
                            author_url,
                            page_url: s(&p["pageURL"]),
                            alt: s(&p["tags"]),
                        });
                    }
                    StockKind::Video => {
                        // Full HD when there is one (medium), else the next size down.
                        let pick = ["medium", "large", "small", "tiny"]
                            .iter()
                            .map(|k| &p["videos"][*k])
                            .find(|r| !s(&r["url"]).is_empty() && n(&r["width"]).max(n(&r["height"])) <= MAX_SIDE);
                        let Some(r) = pick else { continue };
                        let (w, h) = (n(&r["width"]), n(&r["height"]));
                        if q.orientation.is_some_and(|o| !has_orientation(w, h, o)) {
                            continue;
                        }
                        items.push(StockItem {
                            provider: q.provider,
                            kind: q.kind,
                            id: s(&p["id"]),
                            width: w,
                            height: h,
                            duration_s: p["duration"].as_f64(),
                            thumb: s(&r["thumbnail"]),
                            download: s(&r["url"]),
                            download_width: w,
                            download_height: h,
                            ext: "mp4".into(),
                            author,
                            author_url,
                            page_url: s(&p["pageURL"]),
                            alt: s(&p["tags"]),
                        });
                    }
                }
            }
        }
    }
    Ok(StockPage { items, total, more })
}

/// `w`×`h` scaled down (never up) so the longest side is at most `max`.
pub fn fit(w: u32, h: u32, max: u32) -> (u32, u32) {
    let long = w.max(h);
    if long <= max || long == 0 {
        return (w, h);
    }
    let k = max as f64 / long as f64;
    (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1))
}

/// The credit line: "Photo by Joey Farina on Pexels", "Video by … on Pixabay".
pub fn credit(item: &StockItem) -> String {
    let what = match item.kind {
        StockKind::Image => "Photo",
        StockKind::Video => "Video",
    };
    if item.author.trim().is_empty() {
        format!("{what} from {}", item.provider.name())
    } else {
        format!("{what} by {} on {}", item.author.trim(), item.provider.name())
    }
}

/// The file name a downloaded item gets: `pexels-2014422-joey-farina.jpg`.
pub fn file_name(item: &StockItem) -> String {
    let who: String = item
        .author
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(30)
        .collect();
    let id: String = item.id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let provider = match item.provider {
        Provider::Pexels => "pexels",
        Provider::Pixabay => "pixabay",
    };
    if who.is_empty() {
        format!("{provider}-{id}.{}", item.ext)
    } else {
        format!("{provider}-{id}-{who}.{}", item.ext)
    }
}

/// What a project keeps about a stock file (`credits.json`, by media id).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credit {
    pub provider: Provider,
    pub id: String,
    pub credit: String,
    pub author: String,
    pub author_url: String,
    pub page_url: String,
    pub added_ms: u64,
}

impl Credit {
    pub fn of(item: &StockItem, added_ms: u64) -> Credit {
        Credit {
            provider: item.provider,
            id: item.id.clone(),
            credit: credit(item),
            author: item.author.clone(),
            author_url: item.author_url.clone(),
            page_url: item.page_url.clone(),
            added_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(provider: Provider, kind: StockKind) -> StockQuery {
        StockQuery { provider, kind, text: "東京 夜景".into(), orientation: Some(Orientation::Portrait), page: 2 }
    }

    #[test]
    fn requests_carry_the_key_where_each_library_wants_it() {
        let r = request(&q(Provider::Pexels, StockKind::Image), "KEY1");
        assert_eq!(r.url, "https://api.pexels.com/v1/search?query=%E6%9D%B1%E4%BA%AC+%E5%A4%9C%E6%99%AF&per_page=30&page=2&locale=zh-CN&orientation=portrait");
        assert_eq!(r.headers, [("Authorization".to_string(), "KEY1".to_string())]);
        assert!(!r.url.contains("KEY1"));
        let v = request(&q(Provider::Pexels, StockKind::Video), "K");
        assert!(v.url.starts_with("https://api.pexels.com/v1/videos/search?"));
        let p = request(&StockQuery { text: "夜の東京".into(), ..q(Provider::Pixabay, StockKind::Image) }, "a b");
        assert_eq!(p.url, "https://pixabay.com/api/?key=a+b&q=%E5%A4%9C%E3%81%AE%E6%9D%B1%E4%BA%AC&lang=ja&per_page=30&page=2&safesearch=true&image_type=photo&orientation=vertical");
        assert!(p.headers.is_empty());
        assert_eq!(language_of("coffee"), "en");
    }

    #[test]
    fn pexels_answers_become_items_with_their_credit() {
        let body = r#"{"total_results":10000,"page":1,"per_page":1,"next_page":"https://api.pexels.com/v1/search/?page=2",
          "photos":[{"id":3573351,"width":3066,"height":3968,"url":"https://www.pexels.com/photo/trees-during-day-3573351/",
          "photographer":"Lukas Rodriguez","photographer_url":"https://www.pexels.com/@lukas-rodriguez-1845331",
          "src":{"original":"https://images.pexels.com/photos/3573351/pexels-photo-3573351.png","medium":"https://images.pexels.com/photos/3573351/pexels-photo-3573351.png?h=350"},
          "alt":"Brown Rocks During Golden Hour"}]}"#;
        let page = parse(&q(Provider::Pexels, StockKind::Image), body).unwrap();
        assert_eq!((page.total, page.more, page.items.len()), (10000, true, 1));
        let it = &page.items[0];
        assert_eq!((it.ext.as_str(), it.download_width, it.download_height), ("png", 2967, 3840));
        assert!(it.download.ends_with("?auto=compress&cs=tinysrgb&w=2967&h=3840&fit=crop"));
        assert_eq!(credit(it), "Photo by Lukas Rodriguez on Pexels");
        assert_eq!(file_name(it), "pexels-3573351-lukas-rodriguez.png");
        let video = r#"{"total_results":1,"videos":[{"id":1448735,"width":4096,"height":2160,"url":"https://www.pexels.com/video/video-of-forest-1448735/",
          "image":"https://images.pexels.com/videos/1448735/free-video-1448735.jpg","duration":32,"user":{"name":"Ruvim Miksanskiy","url":"https://www.pexels.com/@digitech"},
          "video_files":[{"file_type":"video/mp4","width":640,"height":338,"link":"sd"},{"file_type":"video/mp4","width":4096,"height":2160,"link":"4k-wide"},
                         {"file_type":"video/mp4","width":2732,"height":1440,"link":"1440"},{"file_type":"video/mp4","width":null,"height":null,"link":"hls"}]}]}"#;
        let v = parse(&q(Provider::Pexels, StockKind::Video), video).unwrap();
        assert_eq!((v.items[0].download.as_str(), v.items[0].duration_s, v.more), ("1440", Some(32.0), false), "the largest that fits 4K");
        assert_eq!(credit(&v.items[0]), "Video by Ruvim Miksanskiy on Pexels");
    }

    #[test]
    fn pixabay_answers_become_items_with_their_credit() {
        let body = r#"{"total":4692,"totalHits":500,"hits":[{"id":195893,"pageURL":"https://pixabay.com/en/blossom-bloom-flower-195893/","type":"photo","tags":"blossom, bloom, flower",
          "previewURL":"https://cdn.pixabay.com/photo/2013/10/15/09/12/flower-195893_150.jpg","webformatURL":"https://pixabay.com/get/35bbf209e13e39d2_640.jpg",
          "largeImageURL":"https://pixabay.com/get/ed6a99fd0a76647_1280.jpg","imageWidth":4000,"imageHeight":2250,"user_id":48777,"user":"Josch13"}]}"#;
        let page = parse(&q(Provider::Pixabay, StockKind::Image), body).unwrap();
        let it = &page.items[0];
        assert_eq!((page.total, page.more), (500, true));
        assert_eq!((it.download.as_str(), it.download_width, it.download_height), ("https://pixabay.com/get/ed6a99fd0a76647_1280.jpg", 1280, 720));
        assert_eq!(it.author_url, "https://pixabay.com/users/Josch13-48777/");
        assert_eq!(credit(it), "Photo by Josch13 on Pixabay");
        let video = r#"{"totalHits":2,"hits":[
          {"id":125,"pageURL":"https://pixabay.com/videos/id-125/","tags":"flowers","duration":12,"user_id":1,"user":"Coverr",
           "videos":{"large":{"url":"","width":0,"height":0},"medium":{"url":"m.mp4","width":1920,"height":1080,"thumbnail":"m.jpg"}}},
          {"id":126,"pageURL":"p","duration":5,"user_id":2,"user":"X","videos":{"medium":{"url":"t.mp4","width":1080,"height":1920,"thumbnail":"t.jpg"}}}]}"#;
        let v = parse(&q(Provider::Pixabay, StockKind::Video), video).unwrap();
        assert_eq!(v.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["126"], "only the tall clip for a portrait search");
        assert!(parse(&q(Provider::Pixabay, StockKind::Video), "API rate limit exceeded").unwrap_err().contains("not JSON"));
    }
}
