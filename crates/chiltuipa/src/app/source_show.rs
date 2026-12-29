//! The `:source` command (#244): how a search row shows where it comes from, kept in the program's own settings.

use super::App;
use crate::config::SourceShow;
use crate::source_sign::Origin;
use chilpa_api::navigation::Screen;

impl App {
    /// `source icon | word | off` sets and saves it and says which; `source` alone says which is on.
    pub(super) fn set_source(&mut self, name: &str) -> Result<(), String> {
        if !name.is_empty() {
            let Some(show) = SourceShow::parse(name) else {
                return Err(self.api.t("source icon, source word or source off"));
            };
            self.config.source = show;
            self.config.save()?;
        }
        self.notice = format!("{}: {}", self.api.t("Source of a result"), self.config.source.name());
        Ok(())
    }

    /// `icons on | off` sets and saves it and says which; `icons` alone says which is on.
    pub(super) fn set_icons(&mut self, name: &str) -> Result<(), String> {
        if !name.is_empty() {
            match name {
                "on" => self.config.icons = true,
                "off" => {
                    self.config.icons = false;
                    self.icons.forget();
                }
                _ => return Err(self.api.t("icons on or icons off")),
            }
            self.config.save()?;
        }
        self.notice = format!("{}: {}", self.api.t("Icons"), self.api.t(if self.config.icons { "on" } else { "off" }));
        Ok(())
    }

    /// Whether page and UI signs are drawn: off in screen reader mode, when `:icons off`,
    /// or where the terminal cannot draw emoji (the Linux console, `TERM=dumb`, xterm, `NO_COLOR`).
    pub fn icons_on(&self) -> bool {
        !self.reader.on && self.config.icons && self.terminal.emoji()
    }

    /// How the source is shown: the word in screen reader mode whatever was chosen, because a reader says the
    /// row's words and no picture. With `:icons off`, a source set to `icon` is named in words.
    pub fn source_show(&self) -> SourceShow {
        if self.reader.on || (self.config.source == SourceShow::Icon && !self.config.icons) {
            SourceShow::Word
        } else {
            self.config.source
        }
    }

    /// Lines of the keys sheet about signs: `:icons on | off` and, on a search page, what the signs before the titles mean.
    pub(super) fn source_help(&mut self, lines: &mut Vec<(String, String)>) {
        lines.push((self.api.t("Icons"), self.api.t("Show or hide signs in tabs, page headings and search results: :icons on or :icons off")));
        if self.tabs.current().screen == Screen::Search && self.source_show() == SourceShow::Icon {
            lines.push((self.api.t("Sign before a title"), self.api.t("The sign says where the result comes from; the line of the row under the cursor names it; :source word shows the words")));
        }
    }
}

/// How long what was read about a record's source stands: a server's name can come later or change.
const FRESH: std::time::Duration = std::time::Duration::from_secs(10);

impl App {
    /// The installed sources get their signs before any result does, always in the same order.
    pub(super) fn know_sources(&mut self) {
        let sources = self.api.source_panels().into_iter().filter(|p| !p.name.is_empty()).map(|p| (p.name, p.id)).collect();
        let can = crate::ui::signs_can(self);
        self.signs.know(sources, can);
    }

    /// The origin as its server knows it: one server, one name and sign on every page.
    pub(crate) fn server_origin(&mut self, from: Origin) -> Origin {
        if matches!(from, Origin::Library) { return from; }
        if self.signs.servers.as_ref().is_none_or(|(at, l)| at.elapsed() > FRESH || (l.is_empty() && at.elapsed() > std::time::Duration::from_secs(1))) {
            let list = self.api.servers().into_iter().map(|s| crate::source_sign::Srv { enabled: s.enabled, id: s.id, provider: s.provider, name: s.name, icon: s.icon, product: s.product, address: s.address }).collect();
            self.signs.servers = Some((std::time::Instant::now(), list));
        }
        crate::source_sign::canonical(self.signs.servers.as_ref().map_or(&[], |(_, l)| l), from)
    }

    /// Where a record comes from: the listener's files if any copy is one, otherwise the server or service.
    pub(crate) fn album_from(&mut self, id: i64) -> Origin {
        if id == 0 { return Origin::Library; }
        if let Some((from, read)) = self.album_froms.get(&id) {
            if read.elapsed() < FRESH { return from.clone(); }
        }
        let sources = self.api.album_sources(id);
        let from = match sources.first() {
            Some(first) if !sources.iter().any(|s| s.local) && !first.label.is_empty() => Origin::Named { name: first.label.clone(), id: first.key.clone(), icon: first.icon.clone() },
            _ => Origin::Library,
        };
        let from = self.server_origin(from);
        if self.album_froms.len() > 2000 { self.album_froms.clear(); }
        self.album_froms.insert(id, (from.clone(), std::time::Instant::now()));
        from
    }

    /// The unique non-local source of a record for `provider`: `(key, label, icon)`.
    /// `key` may be either `"provider:id"` or `"provider:<instance>"`.
    pub(crate) fn server_of_album(&mut self, album_id: i64, provider: &str) -> Option<(String, String, String)> {
        if album_id <= 0 {
            return None;
        }
        let prefix = format!("{provider}:");
        let sources = self.api.album_sources(album_id);
        let mut found = sources.into_iter().filter(|s| !s.local && s.key.starts_with(&prefix));
        found.next().filter(|_| found.next().is_none()).map(|s| (s.key, s.label, s.icon))
    }

    /// The server source of what plays now, read from its record (the player's, else the queue entry's).
    fn playing_server_source(&mut self, provider: &str) -> Option<(String, String, String)> {
        let mut album_id = self.playing_album();
        if album_id <= 0 {
            let path = self.now.path.clone();
            if let Some(id) = self.playing_id(&path) {
                album_id = self.api.track_rows(&[id]).into_iter().flatten().next().map_or(0, |row| row.album_id);
            }
        }
        self.server_of_album(album_id, provider)
    }

    /// Where what plays comes from; asked once for each song.
    pub(crate) fn playing_from(&mut self) -> Origin {
        if let Some((path, from)) = &self.playing_from {
            if *path == self.now.path { return from.clone(); }
        }
        // A song of a plugin: its address names the source (`remote:plugin/ID/...`), in a window of the background player
        // too, where the facade itself plays nothing.
        if let Some((_, id)) = crate::reach::provider_of(&self.now.path).filter(|(provider, _)| provider == "plugin") {
            if let Some(p) = self.api.source_panels().into_iter().find(|p| p.id == id && !p.name.is_empty()) {
                let from = Origin::Named { name: p.name, id: p.id, icon: p.icon_image };
                self.playing_from = Some((self.now.path.clone(), from.clone()));
                return from;
            }
            // Its panel is not read yet, or it does not run: the name it was installed with. Gone: no sign of somebody
            // else. Asked anew each frame until the panel is there.
            let name = self.api.plugins().iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
            return Origin::Named { id, name, icon: String::new() };
        }
        // A song of a server: the key in its address is a hash that Chilpa does not hand out, so the server is the
        // one its record names, else the one whose name the player gave, else the one enabled server of that
        // provider. With none or several, and before the servers are read, there is no sign, asked anew each frame,
        // never the provider's own.
        if let Some((provider, _)) = crate::reach::provider_of(&self.now.path) {
            let _ = self.server_origin(Origin::Named { name: String::new(), id: String::new(), icon: String::new() });
            let list = self.signs.servers.as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
            let by_album = self.playing_server_source(&provider);
            let name = self.api.playing_source_name();
            let by_album_srv = by_album.as_ref().and_then(|(key, label, _)| {
                list.iter().find(|s| format!("{}:{}", s.provider, s.id) == *key)
                    .or_else(|| {
                        let mut named = list.iter().filter(|s| s.provider == provider && !label.is_empty() && s.name == *label);
                        named.next().filter(|_| named.next().is_none())
                    })
            });
            let own = by_album_srv
                .or_else(|| {
                    let mut named = list.iter().filter(|s| s.provider == provider && !name.is_empty() && s.name == name);
                    named.next().filter(|_| named.next().is_none())
                })
                .or_else(|| {
                    let mut on = list.iter().filter(|s| s.enabled && s.provider == provider);
                    on.next().filter(|_| on.next().is_none())
                });
            let Some(s) = own else { return Origin::Named { name: String::new(), id: String::new(), icon: String::new() } };
            let icon = by_album.map(|(_, _, i)| i).unwrap_or_default();
            let from = self.server_origin(Origin::Named { name: s.name.clone(), id: format!("{}:{}", s.provider, s.id), icon });
            self.playing_from = Some((self.now.path.clone(), from.clone()));
            return from;
        }
        let name = self.api.playing_source_name();
        let from = if name.is_empty() { Origin::Library } else {
            let panel = self.api.source_panels().into_iter().find(|p| p.name == name || p.id == name).map(|p| (p.id, p.icon_image));
            let server = |app: &mut App| app.api.servers().into_iter().find(|s| s.name == name).map(|s| (s.provider, String::new()));
            let Some((id, icon)) = panel.or_else(|| server(self)) else {
                // The plugins are not read yet: asked again with the next frame.
                return Origin::Named { id: name.clone(), name, icon: String::new() };
            };
            Origin::Named { name, id, icon }
        };
        let from = self.server_origin(from);
        self.playing_from = Some((self.now.path.clone(), from.clone()));
        from
    }
}
