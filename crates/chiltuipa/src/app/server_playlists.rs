//! Playlists of music servers and plugins, next to the library's own.
//!
//! A server's playlist is in the library like any other (Chilpa syncs it), so
//! it opens and plays through the same calls; what differs is whose it is, and
//! that a change to it goes to the server and is only shown once the server
//! has taken it. A plugin's playlist (a negative id) is a card of its source:
//! its tracks are read through the source's album rows.
//!
//! Invariants: an owner is shown by the name the listener gave the server (or
//! the plugin's name), never an address, a user name or a token; a playlist
//! of a server or plugin is deleted only after a question that names where,
//! and "Deleted" is said only once it is gone; adding goes only to a
//! playlist the facade says is open now, and the others are listed with the
//! reason in words; playing a playlist of a server first asks whether the
//! server answers (the same gate as a track), on a thread, so keys stay live
//! and the queue is untouched when it does not answer.

use super::{App, Item, Rows};
use chilpa_api::navigation::{Route, Screen};
use chilpa_api::Playlist;
use super::playlists::{counted, strs};
use chilpa_chiltuipa_playlists::{delete_refusal, marked, plain, DeleteRefusal, Target, Why, MAX_ORIGIN};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// The most songs of a plugin's playlist that are changed at once, as Chilpa has it for adding.
pub(super) const MAX_AT_PLUGIN: usize = 100;

/// How long a deletion that was sent is looked after. A server or plugin that refuses it is named in Chilpa's own words.
const LOOKED_AFTER: Duration = Duration::from_secs(60);

/// The deletions that were sent and are not seen done yet.
#[derive(Default)]
pub(super) struct Deletions {
    /// Each playlist, its name as shown and since when.
    sent: Vec<(i64, String, Instant)>,
    looked: Option<Instant>,
}

/// The songs of a plugin's playlist as its page shows them. They come after the page is opened, and again after a change.
#[derive(Default)]
pub(super) struct PluginPage {
    id: i64,
    songs: Vec<(String, String)>,
    /// Chilpa's count of what its plugins brought, when the songs were looked at last, and when that was.
    seen: i32,
    looked: Option<Instant>,
}

fn songs_of(rows: &[chilpa_api::TrackRow]) -> Vec<(String, String)> {
    rows.iter().map(|row| (row.path.clone(), row.title.clone())).collect()
}

/// What a plugin calls the songs at `places` of its playlist. Nothing when its entries are not the songs of the page
/// (`titles`), or it has no name for one of them: a place on another list would take out another song.
fn members_at(entries: &Value, titles: &[String], places: &[usize]) -> Option<Vec<String>> {
    let entries = entries.as_array()?;
    if !entries.iter().map(|entry| entry["title"].as_str().unwrap_or_default()).eq(titles.iter().map(String::as_str)) {
        return None;
    }
    places.iter().map(|&at| entries.get(at)?["member"].as_str().filter(|member| !member.is_empty()).map(str::to_string)).collect()
}

pub(super) fn playlist_route(id: i64) -> Route {
    Route { screen: Screen::Playlist, id, key: String::new() }
}

/// Whether a change of this playlist of a server is on its way there. Chilpa's calls do not say whether they sent one, and
/// refuse a second one meanwhile: look before the call too, or an earlier change is taken for the new one.
pub(crate) fn change_pending(api: &mut chilpa_api::Chilpa, id: i64) -> bool {
    serde_json::from_str::<Value>(&api.server_playlist_json(id)).is_ok_and(|said| said["pending"] == true)
}

impl App {
    /// The names the listener gave their servers, by the key their playlists carry.
    pub(super) fn origin_names(&mut self) -> HashMap<String, String> {
        let said: HashMap<String, Value> = serde_json::from_str(&self.api.playlist_servers_json()).unwrap_or_default();
        said.into_iter().filter_map(|(key, server)| Some((key, plain(server["name"].as_str()?, MAX_ORIGIN)))).collect()
    }

    /// A playlist's name as drawn: the library's own as it is, a server's or plugin's made plain.
    pub(super) fn shown_name(playlist: &Playlist) -> String {
        if playlist.mixed { playlist.name.clone() } else { plain(&playlist.name, 120) }
    }

    /// Whose a playlist is: empty for the library's own.
    pub(super) fn origin_of(playlist: &Playlist, names: &HashMap<String, String>) -> String {
        if playlist.mixed || playlist.source.is_empty() {
            String::new()
        } else if playlist.id < 0 {
            plain(&playlist.provider, MAX_ORIGIN)
        } else {
            names.get(&playlist.source).cloned().unwrap_or_else(|| plain(&playlist.provider, MAX_ORIGIN))
        }
    }

    /// The row of a playlist on the list: its count, its owner, and "read only" when it is.
    pub(super) fn playlist_row(&mut self, playlist: Playlist, names: &HashMap<String, String>) -> Item {
        let origin = Self::origin_of(&playlist, names);
        let mut detail = marked(&crate::lang::tf("{} track", "{} tracks", playlist.track_count as i64, &strs(&counted(playlist.track_count, &[]))), &origin);
        if !playlist.writable {
            detail = format!("{detail} · {}", crate::lang::t("read only"));
        }
        let name = Self::shown_name(&playlist);
        let from = (!origin.is_empty()).then(|| (origin, playlist.provider.clone()));
        Item::Playlist { id: playlist.id, name, detail, from }
    }

    /// The rows of the list of playlists: the library's own, and those of servers and plugins.
    pub(super) fn playlist_list_items(&mut self) -> Vec<Item> {
        let names = self.origin_names();
        let mut lists = self.api.cached_playlists();
        // Chilpa knows what a plugin is called once its panels were asked for; until then it gives the plugin's id.
        if lists.iter().any(|list| list.id < 0 && list.provider == list.source) {
            self.api.source_panels();
            lists = self.api.cached_playlists();
        }
        self.playlist_list_rows(lists, &names)
    }

    /// The tracks of a playlist in the order shown, which is the one Chilpa kept for it: the page, playing
    /// and the queue all read through here. A plugin's are read from its card.
    pub(super) fn playlist_rows_of(&mut self, id: i64) -> Vec<chilpa_api::TrackRow> {
        if id < 0 {
            return self.api.album_track_rows(id);
        }
        let (order, ascending) = self.song_order(id);
        if order == chilpa_chiltuipa_playlists::SongOrder::Own { self.api.playlist_rows(id) } else { self.api.playlist_rows_sorted(id, order.key(), ascending) }
    }

    /// The rows of one playlist: a heading (with its owner) and its tracks in its order.
    pub(super) fn playlist_track_items(&mut self, id: i64) -> Rows {
        let Some(playlist) = self.api.playlist(id) else {
            return Rows::Failed(crate::lang::t("That playlist is gone"));
        };
        let names = self.origin_names();
        let origin = Self::origin_of(&playlist, &names);
        let (order, ascending) = self.song_order(id);
        let rows = self.playlist_rows_of(id);
        if id < 0 {
            (self.plugin_page.id, self.plugin_page.songs) = (id, songs_of(&rows));
        }
        let count = crate::lang::tf("{} track", "{} tracks", rows.len() as i64, &strs(&counted(rows.len(), &[])));
        let shown = Self::shown_name(&playlist);
        let mut heading = format!("{} · {}", shown, marked(&count, &origin));
        if let Some(by) = self.song_order_heading(order, ascending) {
            heading = format!("{heading} · {by}");
        }
        if !playlist.writable {
            heading = format!("{heading} · {}", crate::lang::t("read only"));
        }
        let mut items = vec![Item::Heading(heading)];
        items.extend(rows.into_iter().map(|row| Item::Track { row, key: String::new() }));
        Rows::Mixed(items)
    }

    /// Reads the open page of a plugin's playlist again when its songs have come or changed: nothing else says so.
    pub(super) fn plugin_page_tick(&mut self) -> bool {
        const FLOOR: Duration = Duration::from_millis(250);
        let at = self.tabs.current();
        if at.screen != Screen::Playlist || at.id >= 0 || at.id != self.plugin_page.id {
            return false;
        }
        let id = at.id;
        let seen = self.api.source_revisions().0;
        if seen == self.plugin_page.seen || self.plugin_page.looked.is_some_and(|at| at.elapsed() < FLOOR) {
            return false;
        }
        (self.plugin_page.seen, self.plugin_page.looked) = (seen, Some(Instant::now()));
        if songs_of(&self.playlist_rows_of(id)) == self.plugin_page.songs {
            return false;
        }
        self.reload_as(true);
        true
    }

    /// The songs of the selected playlist that can play, in order.
    pub(crate) fn playlist_rows_now(&mut self) -> Vec<chilpa_api::TrackRow> {
        match self.selected_playlist() {
            Some((id, _)) => self.playlist_rows_of(id).into_iter().filter(|row| row.available).collect(),
            None => Vec::new(),
        }
    }

    /// Their files.
    pub(crate) fn playlist_paths_now(&mut self) -> Vec<String> {
        self.playlist_rows_now().into_iter().map(|row| row.path).collect()
    }

    /// Plays the playlist that is open or under the cursor, from its start. A playlist of a
    /// server is first held while the server is asked whether it answers.
    pub(super) fn play_playlist(&mut self) -> Result<(), String> {
        let Some((id, name)) = self.selected_playlist() else {
            return Err(self.api.t("Open a playlist, or put the cursor on one, to play it"));
        };
        let rows = self.playlist_rows_now();
        let paths: Vec<String> = rows.iter().map(|row| row.path.clone()).collect();
        if self.hold(&paths, crate::reach::Again::Playlist) {
            return Ok(());
        }
        if paths.is_empty() {
            return Err(self.api.tf("{} has nothing to play", "{} has nothing to play", 1, &[&name]));
        }
        let went = self.start_playlist(id, &rows);
        if went.songs == 0 {
            return Err(went.and(crate::lang::tf("{} has nothing to play", "{} has nothing to play", 1, &[&name])));
        }
        self.notice = went.and(crate::lang::tf("Playing {}", "Playing {}", 1, &[&name]));
        Ok(())
    }

    /// The held play of a playlist, run again after the server answered.
    pub(crate) fn play_playlist_again(&mut self) {
        if let Err(why) = self.play_playlist() {
            self.notice = why;
        }
    }

    /// Whether the plugin a playlist belongs to still works on the last change.
    fn plugin_pending(&mut self, plugin: &str) -> bool {
        serde_json::from_str::<Value>(&self.api.playlist_write_state(plugin)).is_ok_and(|said| said["pending"] == true)
    }

    /// Whether the plugin was handed the change with this request id; it may have answered already.
    fn plugin_took(&mut self, plugin: &str, request: &str) -> bool {
        serde_json::from_str::<Value>(&self.api.playlist_write_state(plugin)).is_ok_and(|said| said["request_id"] == request)
    }

    /// Hands a plugin a change of one of its playlists, as Chilpa's own editor does. False when it did not go.
    fn change_at_plugin(&mut self, plugin: &str, card: &Value, action: &str, with: Value) -> bool {
        let (Some(reference), true) = (card["ref"].as_str(), card["editable"] == true) else { return false };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
        let request = format!("{now}:{action}");
        let mut ask = json!({"ref": reference, "request_id": request});
        for (key, value) in with.as_object().into_iter().flatten() {
            ask[key] = value.clone();
        }
        self.hand_playlist_change(plugin, action, ask);
        self.plugin_took(plugin, &request)
    }

    /// Gives a plugin's playlist another name; its description and whether others see it stay.
    pub(super) fn rename_at_plugin(&mut self, playlist: &Playlist, name: &str) -> Result<(), String> {
        if self.plugin_pending(&playlist.source) {
            return Err(self.api.t("That playlist's server cannot take changes now"));
        }
        let card: Value = serde_json::from_str(&self.api.native_card_info(playlist.id)).unwrap_or_default();
        let with = json!({"title": name, "description": card["description"].as_str().unwrap_or_default(), "public": card["public"] == true});
        if !self.change_at_plugin(&playlist.source, &card, "update", with) {
            return Err(self.api.t("The playlist could not be renamed"));
        }
        self.notice = crate::lang::t_args("Sent rename to {} to the server", &[name]);
        Ok(())
    }

    /// Asks a plugin to take the songs at these places out of its playlist. False when it was not asked; the notice says why.
    pub(super) fn remove_at_plugin(&mut self, id: i64, places: &[usize]) -> bool {
        let Some(playlist) = self.api.playlist(id) else { return false };
        if places.len() > MAX_AT_PLUGIN {
            self.notice = crate::lang::t_args("{} takes at most {} songs at once", &[&Self::shown_name(&playlist), &MAX_AT_PLUGIN.to_string()]);
            return false;
        }
        if self.plugin_pending(&playlist.source) {
            self.notice = self.api.t("That playlist's server cannot take changes now");
            return false;
        }
        let titles: Vec<String> = self.playlist_rows_of(id).into_iter().map(|row| row.title).collect();
        let card: Value = serde_json::from_str(&self.api.native_card_info(id)).unwrap_or_default();
        let sent = members_at(&card["entries"], &titles, places).is_some_and(|members| self.change_at_plugin(&playlist.source, &card, "remove", json!({"members": members})));
        if !sent {
            self.notice = self.api.t("The playlist could not be changed");
        }
        sent
    }

    /// Hands a change of a server's playlist to the player, which has the connection. False when it did not go; the notice says why.
    pub(super) fn send_playlist_change(&mut self, cmd: chilpa_chiltuipa_remote::Cmd) -> bool {
        let super::Playback::Remote(r) = &mut self.playback else { return false };
        match r.player.send(cmd) {
            Ok(()) => {
                // Until the player answers, the window is busy: it ticks fast and shows the answer (or the refusal of an older player) at once.
                r.marks_pending = true;
                true
            }
            Err(why) => {
                self.notice = why.text();
                if why == crate::player::client::Refused::Lost {
                    self.restart_player();
                }
                false
            }
        }
    }

    /// Deletes a playlist at its server or plugin. It answers later: until the playlist is gone the line says only that it was asked.
    pub(super) fn delete_at_source(&mut self, id: i64, name: &str, origin: &str) {
        let sent = if id < 0 {
            let Some(playlist) = self.api.playlist(id) else { return };
            if self.plugin_pending(&playlist.source) {
                self.notice = self.api.t("That playlist's server cannot take changes now");
                return;
            }
            self.api.delete_playlist(id);
            // The request id Chilpa gives it.
            self.plugin_took(&playlist.source, &format!("remove:{id}"))
        } else if self.is_remote() {
            if !self.send_playlist_change(chilpa_chiltuipa_remote::Cmd::DeletePlaylist { playlist: id }) {
                return;
            }
            true
        } else {
            if change_pending(&mut self.api, id) {
                self.notice = self.api.t("That playlist's server cannot take changes now");
                return;
            }
            self.api.delete_playlist(id);
            if self.api.playlist(id).is_none() {
                // Made here and never sent to the server: it is gone at once.
                self.playlist_deleted(id, name);
                return;
            }
            change_pending(&mut self.api, id)
        };
        if !sent {
            let still = self.api.tf("{} was not deleted; it is still there", "{} was not deleted; it is still there", 1, &[name]);
            self.notice = if id < 0 { still } else { self.refused_or(still) };
            return;
        }
        self.deletions.sent.retain(|(other, ..)| *other != id);
        self.deletions.sent.push((id, name.to_string(), Instant::now()));
        self.notice = crate::lang::t_args("Asked {} to delete {}; it leaves the list once it is gone there", &[origin, name]);
    }

    /// Chilpa's own words for a change of a server's playlist it just refused, else `other`.
    pub(super) fn refused_or(&self, other: String) -> String {
        let why = plain(&self.api.now_playing().error, 200);
        if why.is_empty() { other } else { why }
    }

    /// Why a deletion that was sent did not happen, once its server or plugin has answered so. Nothing while it is on
    /// its way, and in a window of a player, which does not see the answer.
    fn deletion_refused(&mut self, id: i64, name: &str) -> Option<String> {
        let still = |app: &App| app.api.tf("{} was not deleted; it is still there", "{} was not deleted; it is still there", 1, &[name]);
        if id > 0 {
            return (!self.is_remote() && !change_pending(&mut self.api, id)).then(|| self.refused_or(still(self)));
        }
        let plugin = self.api.playlist(id)?.source;
        let said: Value = serde_json::from_str(&self.api.playlist_write_state(&plugin)).ok()?;
        // A deletion the plugin took leaves no error: the playlist goes when its list is read again.
        if said["pending"] == true || said["request_id"] != format!("remove:{id}") || said["error"].is_null() {
            return None;
        }
        let why = plain(said["error"].as_str().unwrap_or_default(), 200);
        Some(if why.is_empty() { still(self) } else { why })
    }

    /// Says when a playlist whose deletion was sent is gone, and leaves its page; or why it was refused.
    pub(super) fn deletions_tick(&mut self, library_changed: bool) -> bool {
        const LOOK: Duration = Duration::from_secs(1);
        if self.deletions.sent.is_empty() || (!library_changed && self.deletions.looked.is_some_and(|at| at.elapsed() < LOOK)) {
            return false;
        }
        self.deletions.looked = Some(Instant::now());
        let mut changed = false;
        for (id, name, since) in std::mem::take(&mut self.deletions.sent) {
            if self.api.playlist(id).is_none() {
                if self.tabs.current() == playlist_route(id) {
                    self.playlist_deleted(id, &name);
                } else {
                    // The listener went on meanwhile: the page they are on keeps its place, and the list follows by itself.
                    self.tabs.forget(&playlist_route(id));
                    self.playlists_checked = None;
                    self.notice = self.api.tf("Deleted the playlist {}", "Deleted the playlist {}", 1, &[&name]);
                }
                changed = true;
            } else if let Some(why) = self.deletion_refused(id, &name) {
                // In the place of "Asked ...", which would hide the reason from the screen reader mode.
                self.notice = why;
                changed = true;
            } else if since.elapsed() < LOOKED_AFTER {
                self.deletions.sent.push((id, name, since));
            }
        }
        changed
    }

    /// Sends songs of a plugin to one of its playlists.
    pub(super) fn add_at_plugin(&mut self, id: i64, name: &str, ids: &[i64]) {
        let Some(playlist) = self.api.playlist(id) else {
            self.notice = self.api.t("That playlist is gone");
            return;
        };
        if ids.len() > MAX_AT_PLUGIN {
            self.notice = crate::lang::t_args("{} takes at most {} songs at once", &[name, &MAX_AT_PLUGIN.to_string()]);
            return;
        }
        if self.plugin_pending(&playlist.source) {
            self.notice = self.api.t("That playlist's server cannot take changes now");
            return;
        }
        let origin = Self::origin_of(&playlist, &HashMap::new());
        self.notice = if self.api.write_source_playlist(&playlist.source, id, "", "", ids, &format!("add:{id}")) {
            self.api.tf("Sent {} track to {} on {}; it shows once the server has taken it", "Sent {} tracks to {} on {}; they show once the server has taken them", ids.len() as i64, &strs(&counted(ids.len(), &[name, &origin])))
        } else {
            self.api.tf("{} cannot take these tracks", "{} cannot take these tracks", 1, &[name])
        };
    }

    /// Why a playlist is not deleted from here: the listener may not change it.
    pub(super) fn not_deleted_here(&mut self, id: i64, name: &str) -> Option<String> {
        // A playlist the facade no longer knows is refused as well: nothing is deleted blind.
        let Some(playlist) = self.api.playlist(id) else { return Some(self.api.t("That playlist is gone")) };
        let names = self.origin_names();
        let origin = Self::origin_of(&playlist, &names);
        let refusal = delete_refusal(playlist.mixed, playlist.writable, &origin)?;
        Some(match &refusal {
            DeleteRefusal::Of(origin) => self.api.tf("{} is a playlist of {}; it is not deleted from here", "{} is a playlist of {}; it is not deleted from here", 1, &[name, origin]),
            DeleteRefusal::Source => self.api.tf("{} belongs to its source and cannot be deleted here", "{} belongs to its source and cannot be deleted here", 1, &[name]),
        })
    }

    /// The playlists the picker offers for these tracks: those that take them, and every
    /// other one of a server or plugin with the reason in words, so none is missing without a word.
    pub(super) fn picker_targets(&mut self, ids: &[i64]) -> Vec<Target> {
        let names = self.origin_names();
        let mut seen = HashSet::new();
        let mut targets: Vec<Target> = self
            .api
            .playlist_targets(ids, "")
            .into_iter()
            .map(|t| {
                seen.insert(t.playlist.id);
                let why = (!t.accepts).then_some(if t.playlist.writable { Why::OtherSource } else { Why::ReadOnly });
                Target { id: t.playlist.id, origin: Self::origin_of(&t.playlist, &names), name: Self::shown_name(&t.playlist), present: t.exact, accepts: t.accepts, why }
            })
            .collect();
        for playlist in self.api.cached_playlists() {
            if playlist.mixed || seen.contains(&playlist.id) {
                continue;
            }
            let why = if playlist.writable { Why::NotNow } else { Why::ReadOnly };
            targets.push(Target { id: playlist.id, origin: Self::origin_of(&playlist, &names), name: Self::shown_name(&playlist), present: 0, accepts: false, why: Some(why) });
        }
        targets.sort_by_key(|t| (t.name.to_lowercase(), t.id));
        targets
    }

    /// Why a playlist in the picker does not take the tracks.
    pub fn why_not(&self, why: Why) -> String {
        match why {
            Why::ReadOnly => crate::lang::t("read only"),
            Why::NotNow => crate::lang::t("its server cannot take changes now"),
            Why::OtherSource => crate::lang::t("takes only tracks of its own source"),
        }
    }

    /// The playlist a pick went to, as the picker needs to say it: its name and owner.
    pub(super) fn owner_of_playlist(&mut self, id: i64) -> Option<(String, String)> {
        let playlist = self.api.playlist(id)?;
        if playlist.mixed {
            return None;
        }
        let names = self.origin_names();
        let origin = Self::origin_of(&playlist, &names);
        Some((Self::shown_name(&playlist), origin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_of_a_plugin_go_by_the_plugins_own_names_and_only_from_the_list_that_is_shown() {
        let entries = json!([{"title": "A", "member": "m1"}, {"title": "A", "member": "m2"}, {"title": "B"}]);
        let titles = ["A", "A", "B"].map(String::from);
        assert_eq!(members_at(&entries, &titles, &[1]), Some(vec!["m2".to_string()]));
        assert_eq!(members_at(&entries, &titles, &[0, 1]), Some(vec!["m1".to_string(), "m2".to_string()]));
        assert_eq!(members_at(&entries, &titles, &[2]), None, "the plugin has no name for it");
        assert_eq!(members_at(&entries, &titles[1..], &[0]), None, "another list");
        assert_eq!(members_at(&entries, &["B", "A", "A"].map(String::from), &[0]), None, "another order");
        assert_eq!(members_at(&Value::Null, &[], &[0]), None);
    }
}
