//! Location consent on Mac. Core Location fixes arrive from the Swift host.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

/// What the desktop can say about location right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationStatus {
    pub granted: bool,
    pub geoclue_available: bool,
    pub detail: String,
}

/// One position.
#[derive(Debug, Clone, Copy)]
pub struct LocationFix {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_meters: f64,
}

static LAST_FIX: Mutex<Option<LocationFix>> = Mutex::new(None);

/// Stored grant.
///
/// # Errors
/// IO error writing the grant file.
pub fn set_granted(state_dir: &Path, granted: bool) -> std::io::Result<()> {
    fs::create_dir_all(state_dir)?;
    let body = if granted {
        "{\"granted\":true}"
    } else {
        "{\"granted\":false}"
    };
    fs::write(state_dir.join("location_permission.json"), body)
}

/// True when the user granted location.
#[must_use]
pub fn is_granted(state_dir: &Path) -> bool {
    fs::read_to_string(state_dir.join("location_permission.json")).is_ok_and(|s| s.contains("true"))
}

/// Remember a Core Location fix from the host.
pub fn note_fix(fix: LocationFix) {
    *LAST_FIX
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(fix);
}

/// Status used by DeviceApi.
#[must_use]
pub fn status(state_dir: &Path) -> LocationStatus {
    let granted = is_granted(state_dir);
    LocationStatus {
        granted,
        geoclue_available: granted
            || LAST_FIX
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_some(),
        detail: if granted {
            "Core Location is allowed.".to_owned()
        } else {
            "Allow Location in System Settings → Privacy & Security → Location Services.".to_owned()
        },
    }
}

/// Current fix from the host.
///
/// # Errors
/// Never fails; missing permission returns `Ok(None)`.
pub fn current_location(state_dir: &Path) -> Result<Option<LocationFix>, String> {
    if !is_granted(state_dir) {
        return Ok(None);
    }
    Ok(*LAST_FIX
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// True when `fix` is inside `lat/lon/radius_m`.
#[must_use]
pub fn inside_place(fix: LocationFix, lat: f64, lon: f64, radius_m: f64) -> bool {
    haversine_m(fix.latitude, fix.longitude, lat, lon) <= radius_m.max(0.0)
}

fn haversine_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r = 6_371_000.0;
    let p1 = lat1.to_radians();
    let p2 = lat2.to_radians();
    let dp = (lat2 - lat1).to_radians();
    let dl = (lon2 - lon1).to_radians();
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * r * a.sqrt().asin()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inside_place_matches_nearby_fix() {
        let fix = LocationFix {
            latitude: 43.65,
            longitude: -79.38,
            accuracy_meters: 20.0,
        };
        assert!(inside_place(fix, 43.65, -79.38, 50.0));
        assert!(!inside_place(fix, 45.0, -75.0, 50.0));
    }
}
