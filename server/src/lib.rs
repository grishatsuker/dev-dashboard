//! Dev Dashboard: a small core and its plugins.
//!
//! The core scans each plugin on a timer, keeps the last good data, and serves one page on 127.0.0.1.
//! A plugin reads one source. It can add work items, "needs you" reasons, buttons, and parts of the page.
//! To add private plugins, depend on this crate and call [`run`] with `plugins::all()` plus your own.
mod core;
pub mod delta;
pub mod plugins;
mod serve;
pub mod term;
pub mod util;

pub use crate::core::{Core, Cx};
pub use serve::run;
pub use {regex, serde_json, ureq};

use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use util::Res;

/// Seconds between scans.
#[derive(Clone, Copy)]
pub struct Every {
    /// while the page is open
    pub open: u64,
    /// while the page is closed; None: do not scan then. The button's count and the notifications use these scans.
    pub closed: Option<u64>,
}

/// One feature. Only `id` is necessary; leave out what you do not use.
#[allow(unused_variables)]
pub trait Plugin: Send + Sync {
    /// Also the name of the config section, and the name that page.js uses.
    fn id(&self) -> &'static str;

    /// Plugins that must be on. Register them before this one.
    fn needs(&self) -> &'static [&'static str] {
        &[]
    }
    /// Plugins that must scan once before this one does, if they are on. `needs` implies this.
    fn after(&self) -> &'static [&'static str] {
        &[]
    }
    /// Is the config complete? The error says what is missing.
    /// With no config section the plugin is then off; with an incomplete one, the page also shows the error.
    fn check(&self, config: &Value) -> Res<()> {
        Ok(())
    }
    /// None: this plugin has no scan.
    fn every(&self) -> Option<Every> {
        None
    }
    /// Read the source. The core shows an error and keeps the last good data.
    fn scan(&self, cx: &Cx) -> Res<Value> {
        Ok(Value::Null)
    }
    /// Add items to the Work section, or add data and reasons to the items of earlier plugins. Do not call a source here.
    fn work(&self, cx: &Cx, items: &mut Vec<Item>) {}
    /// A button on the page: `dash.post(id, name, request)`. Return `util::UNKNOWN` for an ID that you do not know.
    fn action(&self, cx: &Cx, name: &str, request: &Value) -> Res<Value> {
        Err(util::UNKNOWN.into())
    }
    /// The plugin's JavaScript: `include_str!("page.js")`.
    fn page(&self) -> &'static str {
        ""
    }
}

/// One card in the Work section.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    /// One line under the name.
    pub about: String,
    /// ISO time. Newer items come first.
    pub at: String,
    /// An agent works on it now.
    pub busy: bool,
    pub thread: Option<String>,
    /// What a notification opens.
    pub link: Option<String>,
    /// Ticket keys such as ABC-123, so that plugins can match items.
    pub keys: BTreeSet<String>,
    /// More text for the page's filter.
    pub search: String,
    pub attn: Vec<Reason>,
    /// Plugin ID -> anything its page.js needs for this item.
    pub data: Map<String, Value>,
}

/// Why an item needs the user.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Reason {
    /// A new key means that something new happened.
    pub key: String,
    pub text: String,
    /// bad, wait or ok
    pub tone: &'static str,
    /// A click on it opens this address.
    pub link: Option<String>,
    /// More text, shown when the pointer is on it.
    pub title: String,
    /// Put the item at the top of "Needs you".
    pub first: bool,
    /// Send a macOS notification when it is new.
    pub notify: bool,
    /// The core sets this to the plugin's ID.
    pub source: String,
}
