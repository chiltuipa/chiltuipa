//! Re-exports `chilpa-chiltuipa-radio` and keeps the saved-stations file on the real
//! configuration folder (not the overlay profile).

pub use chilpa_chiltuipa_radio::*;

use std::path::PathBuf;

fn config_dir() -> Option<PathBuf> {
    let base = crate::overlay::real_config_base()
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()))
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("chiltuipa"))
}

/// Saved stations live in the user's own configuration folder.
pub fn stations_path() -> Option<PathBuf> {
    Some(config_dir()?.join("stations.json"))
}

/// Which station was on, and the names of recent ones, live beside `stations.json`, never in Chilpa's files.
pub fn last_station_path() -> Option<PathBuf> {
    Some(config_dir()?.join("last-radio.json"))
}

pub fn load_last() -> LastRadio {
    last_station_path().map(|path| LastRadio::load_from(&path)).unwrap_or_default()
}

pub fn save_last(last: &LastRadio) -> Result<()> {
    let path = last_station_path().ok_or(RadioError::SaveFailed)?;
    last.save_to(&path)
}

pub fn update_last(change: impl FnOnce(&mut LastRadio)) -> Result<()> {
    let path = last_station_path().ok_or(RadioError::SaveFailed)?;
    let mut last = LastRadio::load_from(&path);
    change(&mut last);
    last.save_to(&path)
}

pub fn load_stations() -> Stations {
    stations_path().map(|path| Stations::load_from(&path)).unwrap_or_default()
}

/// The list as the file holds it now; `None` without a file.
pub fn read_stations() -> Result<Option<Stations>> {
    stations_path().map_or(Ok(None), |path| Stations::read_from(&path))
}

/// One change to the saved list, made to what the file holds now ([`Stations::change`]).
pub fn change_stations<T>(stations: &mut Stations, change: impl FnOnce(&mut Stations) -> Result<T>) -> Result<T> {
    let path = stations_path().ok_or(RadioError::SaveFailed)?;
    stations.change(&path, change)
}

pub fn save_stations(stations: &Stations) -> Result<()> {
    let path = stations_path().ok_or(RadioError::SaveFailed)?;
    stations.save_to(&path)
}
