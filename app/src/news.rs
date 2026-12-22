//! Which reasons in the feed are new since the last poll.
use serde_json::Value;
use std::collections::HashSet;

pub struct News {
    pub title: String,
    pub body: String,
    pub link: Option<String>,
}
/// The reasons of one poll, and the plugins that had data then.
#[derive(Default)]
pub struct Seen {
    reasons: HashSet<String>,
    loaded: HashSet<String>,
}
fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

impl Seen {
    pub fn new(feed: &Value) -> Seen {
        let reasons = list(&feed["items"]).flat_map(|i| list(&i["attn"])).map(|r| text(&r["key"])).collect();
        Seen { reasons, loaded: list(&feed["loaded"]).map(text).collect() }
    }
}

/// The first data of a plugin is its starting point, not news. A plugin says which reasons can notify.
pub fn news(before: &Seen, feed: &Value) -> Vec<News> {
    let new = |r: &&Value| r["notify"] == true && before.loaded.contains(&text(&r["source"])) && !before.reasons.contains(&text(&r["key"]));
    list(&feed["items"])
        .filter_map(|i| {
            let new: Vec<String> = list(&i["attn"]).filter(new).map(|r| text(&r["text"])).collect();
            (!new.is_empty()).then(|| News { title: text(&i["name"]), body: new.join("\n"), link: i["link"].as_str().map(String::from) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(key: &str, notify: bool) -> Value {
        json!({"key": key, "text": format!("t-{key}"), "notify": notify, "source": "github"})
    }

    #[test]
    fn only_new_reasons_are_news() {
        let before = Seen::new(&json!({"loaded": ["github"], "items": [{"attn": [r("old", true)]}]}));
        let feed = json!({"loaded": ["github"], "items": [{"name": "A", "link": "x", "attn": [r("old", true), r("new", true), r("agent", false)]}, {"name": "C", "attn": [r("old", true)]}]});
        let got: Vec<_> = news(&before, &feed).into_iter().map(|n| (n.title, n.body, n.link)).collect();
        assert_eq!(got, [("A".to_string(), "t-new".to_string(), Some("x".to_string()))]);
        assert!(news(&Seen::new(&feed), &feed).is_empty());
    }

    #[test]
    fn a_source_that_just_loaded_is_not_news() {
        let feed = json!({"loaded": ["threads", "github"], "items": [{"name": "A", "attn": [r("a", true)]}]});
        assert!(news(&Seen::default(), &feed).is_empty());
        assert!(news(&Seen::new(&json!({"loaded": ["threads"], "items": []})), &feed).is_empty());
    }
}
