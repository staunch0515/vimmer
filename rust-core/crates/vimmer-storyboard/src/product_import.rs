//! A product from its web page: what a product video needs (name, price, colours, pictures,
//! clips, the page's words), read from what the page and its shop publish. Pure: the CLI fetches
//! (`vimmer product import`), this reads.
//!
//! Three sources, the most exact first:
//! 1. **The shop's own data** ([`shopify_product`]): a Shopify shop publishes each product as JSON
//!    at `<shop>/products/<handle>.js` (title, vendor, type, price in the smallest unit, variants
//!    with SKUs, every picture). A landing page names its product by linking to it
//!    ([`page_facts`]`.product_links`).
//! 2. **The page's standard marks**: schema.org `Product` in JSON-LD, and OpenGraph.
//! 3. **The page itself**: its visible text (for a model to pick the selling points from), its
//!    pictures (with their alt text) and its clips.
//!
//! What the page says stays the page's: claims keep their footnotes ("※本公司调查" …), which the
//! page's text carries for whoever writes the video's words ([`footnotes`]).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What one page says about itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PageFacts {
    pub title: String,
    pub description: String,
    pub og_image: Option<String>,
    /// `myshopify` domain or another sign that the shop is a Shopify shop.
    pub shopify: bool,
    /// `/products/<handle>` links, in page order, without repeats.
    pub product_links: Vec<String>,
    /// schema.org Product objects found in JSON-LD.
    pub ld_products: Vec<Value>,
    /// Pictures: absolute URL and alt text, in page order, without repeats (the largest of a
    /// `srcset`).
    pub images: Vec<PageImage>,
    /// Clips (`<video src>`, `<source src>`), absolute.
    pub videos: Vec<String>,
    /// The visible text, a line per block.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageImage {
    pub url: String,
    pub alt: String,
    /// Where its tag starts in the page's HTML (for [`marked_text`]).
    #[serde(default)]
    pub at: usize,
}

/// An attribute's value in a tag's text (`name="…"` or `name='…'`), HTML entities decoded.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        // A whole attribute name: preceded by a space, followed by `=`.
        let before_ok = at > 0 && lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = tag[at + name.len()..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let rest = rest[1..].trim_start();
        let (q, body) = match rest.chars().next()? {
            c @ ('"' | '\'') => (c, &rest[1..]),
            _ => (' ', rest),
        };
        let end = body.find(|c: char| if q == ' ' { c.is_whitespace() || c == '>' } else { c == q }).unwrap_or(body.len());
        return Some(decode_entities(&body[..end]));
    }
    None
}

/// The common HTML entities decoded.
pub fn decode_entities(s: &str) -> String {
    let mut out = s.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&#039;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ");
    // Numeric entities.
    while let Some(i) = out.find("&#") {
        let Some(j) = out[i..].find(';').map(|j| i + j) else { break };
        let code = &out[i + 2..j];
        let ch = if let Some(hex) = code.strip_prefix(['x', 'X']) { u32::from_str_radix(hex, 16).ok() } else { code.parse::<u32>().ok() }.and_then(char::from_u32);
        match ch {
            Some(c) if j - i <= 10 => out.replace_range(i..=j, &c.to_string()),
            _ => break,
        }
    }
    out
}

/// `href` made absolute against the page's `base` (`https://host/path`).
pub fn absolute(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with("data:") || href.starts_with("javascript:") || href.starts_with('#') {
        return None;
    }
    if href.starts_with("https://") || href.starts_with("http://") {
        return Some(href.to_string());
    }
    let (scheme, rest) = base.split_once("://")?;
    let host = rest.split('/').next()?;
    if let Some(r) = href.strip_prefix("//") {
        return Some(format!("{scheme}://{r}"));
    }
    if href.starts_with('/') {
        return Some(format!("{scheme}://{host}{href}"));
    }
    let dir = base.rsplit_once('/').map_or(base, |(d, _)| d);
    Some(format!("{dir}/{href}"))
}

/// The largest picture of a `srcset` (`url 400w, url 800w` or `url 1x, url 2x`).
fn largest_of_srcset(srcset: &str) -> Option<String> {
    srcset
        .split(',')
        .filter_map(|part| {
            let mut it = part.split_whitespace();
            let url = it.next()?;
            let size = it.next().map_or(1.0, |d| d.trim_end_matches(['w', 'x']).parse::<f64>().unwrap_or(1.0));
            Some((size, url.to_string()))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, u)| u)
}

/// The same picture at another size (Shopify's `_400x`, `width=` query) shares this key.
fn picture_key(url: &str) -> String {
    let path = url.split('?').next().unwrap_or(url);
    let mut key = path.to_string();
    // `name_400x.jpg`, `name_400x400.jpg`, `name_400x@2x.jpg` → `name.jpg`.
    if let Some((stem, ext)) = key.rsplit_once('.') {
        if let Some(i) = stem.rfind('_') {
            let tail = &stem[i + 1..];
            if tail.chars().all(|c| c.is_ascii_digit() || c == 'x' || c == '@') && tail.contains('x') {
                key = format!("{}.{ext}", &stem[..i]);
            }
        }
    }
    key
}

/// Everything [`PageFacts`] holds, read from a page's HTML at `url`.
pub fn page_facts(url: &str, html: &str) -> PageFacts {
    let mut f = PageFacts::default();
    let lower = html.to_ascii_lowercase();
    f.shopify = lower.contains("cdn.shopify.com") || lower.contains("myshopify.com") || lower.contains("window.shopify");
    // Tags, in order.
    let mut seen_pictures = std::collections::BTreeSet::new();
    let mut i = 0;
    while let Some(start) = html[i..].find('<').map(|s| i + s) {
        let Some(end) = html[start..].find('>').map(|e| start + e) else { break };
        let tag = &html[start..=end];
        let name: String = tag[1..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        match name.as_str() {
            "title" => {
                if let Some(close) = lower[end..].find("</title>") {
                    f.title = decode_entities(html[end + 1..end + close].trim());
                }
            }
            "meta" => {
                let key = attr(tag, "property").or_else(|| attr(tag, "name")).unwrap_or_default().to_ascii_lowercase();
                let content = attr(tag, "content").unwrap_or_default();
                match key.as_str() {
                    "og:description" | "description" if f.description.is_empty() => f.description = content,
                    "og:image" if f.og_image.is_none() => f.og_image = absolute(url, &content),
                    _ => {}
                }
            }
            "a" => {
                if let Some(href) = attr(tag, "href") {
                    if let Some(abs) = absolute(url, &href) {
                        let path = abs.split(['?', '#']).next().unwrap_or(&abs).to_string();
                        if path.contains("/products/") && !f.product_links.contains(&path) {
                            f.product_links.push(path);
                        }
                    }
                }
            }
            "img" | "source" => {
                let src = attr(tag, "srcset").and_then(|s| largest_of_srcset(&s)).or_else(|| attr(tag, "data-src")).or_else(|| attr(tag, "src"));
                if let Some(abs) = src.and_then(|s| absolute(url, &s)) {
                    let is_video = name == "source" && (abs.contains(".mp4") || abs.contains(".webm") || attr(tag, "type").is_some_and(|t| t.starts_with("video")));
                    if is_video {
                        if !f.videos.contains(&abs) {
                            f.videos.push(abs);
                        }
                    } else if name == "img" && seen_pictures.insert(picture_key(&abs)) {
                        f.images.push(PageImage { url: abs, alt: attr(tag, "alt").unwrap_or_default(), at: start });
                    }
                }
            }
            "video" => {
                if let Some(abs) = attr(tag, "src").and_then(|s| absolute(url, &s)) {
                    if !f.videos.contains(&abs) {
                        f.videos.push(abs);
                    }
                }
            }
            "script" => {
                let close = lower[end..].find("</script>").map_or(html.len(), |c| end + c);
                if attr(tag, "type").is_some_and(|t| t.eq_ignore_ascii_case("application/ld+json")) {
                    if let Ok(v) = serde_json::from_str::<Value>(html[end + 1..close].trim()) {
                        collect_products(&v, &mut f.ld_products);
                    }
                }
                i = close;
                continue;
            }
            "style" | "noscript" | "svg" => {
                let close_tag = format!("</{name}>");
                i = lower[end..].find(&close_tag).map_or(html.len(), |c| end + c);
                continue;
            }
            _ => {}
        }
        i = end + 1;
    }
    f.text = visible_text(html);
    f
}

fn collect_products(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| collect_products(x, out)),
        Value::Object(o) => {
            let is_product = match &o.get("@type") {
                Some(Value::String(t)) => t == "Product",
                Some(Value::Array(ts)) => ts.iter().any(|t| t == "Product"),
                _ => false,
            };
            if is_product {
                out.push(v.clone());
            }
            if let Some(g) = o.get("@graph") {
                collect_products(g, out);
            }
        }
        _ => {}
    }
}

/// The page's visible words, a line per block (scripts, styles and tags left out; blank lines
/// and repeated lines dropped).
pub fn visible_text(html: &str) -> String {
    marked_text(html, &[])
}

/// [`visible_text`] with a mark on its own line where each picture stands: `marks` are the
/// pictures' tag positions ([`PageImage::at`]) and their ids, written `[P07]`. The words around
/// a mark say what the picture shows, which its alt text rarely does.
pub fn marked_text(html: &str, marks: &[(usize, String)]) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut i = 0;
    let block = ["p", "div", "br", "li", "h1", "h2", "h3", "h4", "h5", "h6", "tr", "td", "th", "dt", "dd", "section", "figcaption", "span"];
    while i < html.len() {
        if html.as_bytes()[i] == b'<' {
            let end = html[i..].find('>').map_or(html.len(), |e| i + e);
            let name: String = html[i + 1..end.min(html.len())].trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
            if matches!(name.as_str(), "script" | "style" | "noscript" | "svg" | "head") && !html[i + 1..].starts_with('/') {
                let close = format!("</{name}>");
                i = lower[end..].find(&close).map_or(html.len(), |c| end + c + close.len());
                continue;
            }
            if block.contains(&name.as_str()) && name != "span" {
                out.push('\n');
            }
            for (_, id) in marks.iter().filter(|(at, _)| *at == i) {
                out.push_str(&format!("\n[{id}]\n"));
            }
            i = end + 1;
            continue;
        }
        let next = html[i..].find('<').map_or(html.len(), |n| i + n);
        out.push_str(&html[i..next]);
        i = next;
    }
    let mut lines: Vec<String> = Vec::new();
    for l in decode_entities(&out).lines() {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if !l.is_empty() && lines.last() != Some(&l) {
            lines.push(l);
        }
    }
    lines.join("\n")
}

/// The page's footnotes: lines starting with ※ (claims' sources, "※本公司调查").
pub fn footnotes(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in text.lines().map(str::trim).filter(|l| l.starts_with('※')) {
        if !out.iter().any(|x| x == l) {
            out.push(l.to_string());
        }
    }
    out
}

/// Which of `links` (`/products/<handle>` URLs) the page is about: the one whose handle shares
/// the most words with the page's own address and title, else the first.
pub fn main_product_link(page_url: &str, title: &str, links: &[String]) -> Option<String> {
    let words = |s: &str| -> Vec<String> { s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2).map(String::from).collect() };
    let page_words: Vec<String> = [words(page_url), words(title)].concat();
    links
        .iter()
        .map(|l| {
            let handle = l.rsplit("/products/").next().unwrap_or("");
            let score = words(handle).iter().filter(|w| page_words.contains(w)).count();
            (score, l)
        })
        .max_by(|a, b| a.0.cmp(&b.0).then(std::cmp::Ordering::Greater))
        .map(|(_, l)| l.clone())
}

/// A product as the video needs it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Product {
    pub name: String,
    pub vendor: String,
    pub kind: String,
    /// In the shop's currency's main unit (yen, dollars).
    pub price: Option<f64>,
    pub currency: Option<String>,
    pub variants: Vec<Variant>,
    /// The variant options' values (colours, sizes), without repeats.
    pub options: Vec<(String, Vec<String>)>,
    pub images: Vec<PageImage>,
    pub description: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Variant {
    pub title: String,
    pub price: Option<f64>,
    pub sku: String,
    pub available: bool,
}

/// Currencies without minor units (Shopify's `.js` prices are in minor units otherwise).
const NO_MINOR_UNIT: [&str; 4] = ["JPY", "KRW", "VND", "CLP"];

/// A Shopify product (`<shop>/products/<handle>.js`) as a [`Product`]. Prices there are in cents
/// (also for yen: ¥49,500 is 4950000), so they are divided by 100.
pub fn shopify_product(v: &Value, url: &str, currency: Option<&str>) -> Product {
    let money = |x: &Value| x.as_f64().map(|c| c / 100.0);
    let _ = NO_MINOR_UNIT;
    let options: Vec<(String, Vec<String>)> = v["options"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| (o["name"].as_str().unwrap_or("").to_string(), o["values"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()))
        .collect();
    Product {
        name: v["title"].as_str().unwrap_or("").to_string(),
        vendor: v["vendor"].as_str().unwrap_or("").to_string(),
        kind: v["type"].as_str().unwrap_or("").to_string(),
        price: money(&v["price"]),
        currency: currency.map(String::from),
        variants: v["variants"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| Variant { title: x["title"].as_str().unwrap_or("").to_string(), price: money(&x["price"]), sku: x["sku"].as_str().unwrap_or("").to_string(), available: x["available"].as_bool().unwrap_or(true) })
            .collect(),
        options,
        images: v["images"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str())
            .filter_map(|s| absolute(url, s))
            .map(|u| PageImage { url: u, alt: String::new(), at: 0 })
            .collect(),
        description: visible_text(v["description"].as_str().unwrap_or("")),
        url: url.to_string(),
    }
}

/// A schema.org Product (JSON-LD) as a [`Product`].
pub fn ld_product(v: &Value, url: &str) -> Product {
    let offer = match &v["offers"] {
        Value::Array(a) => a.first().cloned().unwrap_or(Value::Null),
        o => o.clone(),
    };
    let images: Vec<String> = match &v["image"] {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from).or_else(|| x["url"].as_str().map(String::from))).collect(),
        Value::Object(o) => o.get("url").and_then(|u| u.as_str()).map(|u| vec![u.to_string()]).unwrap_or_default(),
        _ => vec![],
    };
    let price = offer["price"].as_f64().or_else(|| offer["price"].as_str().and_then(|p| p.replace(',', "").parse().ok())).or_else(|| offer["lowPrice"].as_f64());
    Product {
        name: v["name"].as_str().unwrap_or("").to_string(),
        vendor: v["brand"]["name"].as_str().or(v["brand"].as_str()).unwrap_or("").to_string(),
        kind: v["category"].as_str().unwrap_or("").to_string(),
        price,
        currency: offer["priceCurrency"].as_str().map(String::from),
        variants: Vec::new(),
        options: Vec::new(),
        images: images.into_iter().filter_map(|i| absolute(url, &i)).map(|u| PageImage { url: u, alt: String::new(), at: 0 }).collect(),
        description: v["description"].as_str().unwrap_or("").to_string(),
        url: url.to_string(),
    }
}

/// A price as a shop writes it: `¥49,500`, `$129.00`.
pub fn price_text(price: f64, currency: Option<&str>) -> String {
    let whole = price.fract() == 0.0;
    let n = if whole { format!("{}", price as i64) } else { format!("{price:.2}") };
    let (int, frac) = n.split_once('.').map_or((n.as_str(), None), |(a, b)| (a, Some(b)));
    let mut grouped = String::new();
    for (k, c) in int.chars().rev().enumerate() {
        if k > 0 && k % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let mut num: String = grouped.chars().rev().collect();
    if let Some(f) = frac {
        num = format!("{num}.{f}");
    }
    match currency {
        Some("JPY") => format!("¥{num}"),
        Some("CNY") => format!("¥{num}"),
        Some("USD") => format!("${num}"),
        Some("EUR") => format!("€{num}"),
        Some(c) => format!("{num} {c}"),
        None => num,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PAGE: &str = r#"<html><head><title>KINUJO Silk Premium Dryer｜丝柔高级吹风机</title>
      <meta property="og:description" content="丝柔高级吹风机。2.7㎥/分大风量">
      <meta property="og:image" content="//cdn.shopify.com/s/files/og.png?v=1">
      <script type="application/ld+json">{"@context":"https://schema.org","@graph":[{"@type":"BreadcrumbList"},{"@type":"Product","name":"Dryer","offers":{"price":"49,500","priceCurrency":"JPY"},"image":["/img/a.jpg"]}]}</script>
      <style>.x{color:red}</style></head>
      <body><script>window.Shopify = {};</script>
      <h2>FEATURES</h2><p>大风量速干&amp;美艳</p><p>※本公司调查。</p><p>※本公司调查。</p>
      <img src="/cdn/a_400x.jpg" alt="main"><img srcset="/cdn/a_800x.jpg 800w, /cdn/a_1600x.jpg 1600w" alt="dup">
      <img data-src="//cdn.example.com/b.webp" alt="side"><img src="data:image/gif;base64,xx">
      <a href="/zh/products/kinujo-iron-case">case</a><a href="/zh/products/kinujo-silk-premium-dryer?v=1">buy</a>
      <video autoplay><source src="/cdn/clip.mp4" type="video/mp4"></video></body></html>"#;

    #[test]
    fn a_page_gives_its_marks_pictures_clips_and_words() {
        let f = page_facts("https://kinujo.jp/zh/pages/products_dryer_premium", PAGE);
        assert_eq!(f.title, "KINUJO Silk Premium Dryer｜丝柔高级吹风机");
        assert!(f.shopify);
        assert_eq!(f.og_image.as_deref(), Some("https://cdn.shopify.com/s/files/og.png?v=1"));
        assert_eq!(f.ld_products.len(), 1);
        assert_eq!(f.images.iter().map(|i| i.url.as_str()).collect::<Vec<_>>(), ["https://kinujo.jp/cdn/a_400x.jpg", "https://cdn.example.com/b.webp"], "a picture at two sizes once");
        assert_eq!(f.videos, ["https://kinujo.jp/cdn/clip.mp4"]);
        assert_eq!(f.product_links, ["https://kinujo.jp/zh/products/kinujo-iron-case", "https://kinujo.jp/zh/products/kinujo-silk-premium-dryer"]);
        assert!(f.text.contains("大风量速干&美艳") && !f.text.contains("color:red") && !f.text.contains("window.Shopify"));
        assert_eq!(footnotes(&f.text), ["※本公司调查。"]);
        let marked = marked_text(PAGE, &[(f.images[0].at, "P01".into()), (f.images[1].at, "P02".into())]);
        let lines: Vec<&str> = marked.lines().collect();
        let at = lines.iter().position(|l| *l == "[P01]").expect("marked");
        assert_eq!(&lines[at - 1..=at + 1], ["※本公司调查。", "[P01]", "[P02]"], "each picture where it stands: {marked}");
        assert_eq!(main_product_link("https://kinujo.jp/zh/pages/products_dryer_premium", &f.title, &f.product_links).unwrap(), "https://kinujo.jp/zh/products/kinujo-silk-premium-dryer");
        let p = ld_product(&f.ld_products[0], "https://kinujo.jp/x");
        assert_eq!((p.name.as_str(), p.price, p.currency.as_deref(), p.images[0].url.as_str()), ("Dryer", Some(49500.0), Some("JPY"), "https://kinujo.jp/img/a.jpg"));
    }

    #[test]
    fn a_shopify_product_reads_with_prices_in_the_main_unit() {
        let v = json!({"title": "KINUJO Silk Premium Dryer（透明银/都市棕）", "vendor": "KINUJO", "type": "吹风机", "price": 4950000,
            "options": [{"name": "颜色", "values": ["透明银", "都市棕"]}, {"name": "保修", "values": ["2年"]}],
            "variants": [{"title": "透明银 / 2年", "price": 4950000, "sku": "HP001-SV", "available": true}],
            "images": ["//cdn.shopify.com/s/files/7.jpg?v=1"], "description": "<p>深邃温柔的丝滑气流</p><p>产品特点</p>"});
        let p = shopify_product(&v, "https://kinujo.jp/zh/products/kinujo-silk-premium-dryer", Some("JPY"));
        assert_eq!((p.price, p.variants[0].sku.as_str()), (Some(49500.0), "HP001-SV"));
        assert_eq!(p.options[0], ("颜色".to_string(), vec!["透明银".to_string(), "都市棕".to_string()]));
        assert_eq!(p.images[0].url, "https://cdn.shopify.com/s/files/7.jpg?v=1");
        assert_eq!(p.description, "深邃温柔的丝滑气流\n产品特点");
        assert_eq!(price_text(49500.0, Some("JPY")), "¥49,500");
        assert_eq!(price_text(1299.5, Some("USD")), "$1,299.50");
    }
}
