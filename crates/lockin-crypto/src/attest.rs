use sha2::{Digest, Sha512};

use crate::identity::hex_decode_48;

const FAKE_MAGIC: &[u8] = b"LOCKINFSNP";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// Empty report, or a fake report that is not pinned. Clients must not upload key shares.
    DevOnly,
    /// Fake report whose measurement is pinned and whose report data matches this session.
    FakeMatch,
    /// Bytes that are not a fake report. Real SNP verification is not linked into this build.
    Unverified,
}

#[must_use]
pub fn report_data(tls_spki: &[u8], nonce: &[u8]) -> [u8; 64] {
    let mut hasher = Sha512::new();
    hasher.update(tls_spki);
    hasher.update(nonce);
    let digest = hasher.finalize();
    let mut out = [0u8; 64];
    out.copy_from_slice(&digest);
    out
}

#[must_use]
pub fn fake_report(measurement: &[u8; 48], report_data: &[u8; 64]) -> Vec<u8> {
    let mut out = Vec::with_capacity(FAKE_MAGIC.len() + 48 + 64);
    out.extend_from_slice(FAKE_MAGIC);
    out.extend_from_slice(measurement);
    out.extend_from_slice(report_data);
    out
}

#[must_use]
pub fn judge(report: &[u8], expected_report_data: &[u8; 64], pinned: Option<&[u8; 48]>) -> Trust {
    if report.is_empty() {
        return Trust::DevOnly;
    }
    let Some((measurement, data)) = parse_fake(report) else {
        return Trust::Unverified;
    };
    if &data != expected_report_data {
        return Trust::DevOnly;
    }
    match pinned {
        Some(pin) if pin == &measurement => Trust::FakeMatch,
        _ => Trust::DevOnly,
    }
}

#[must_use]
pub fn shares_allowed(trust: Trust) -> bool {
    matches!(trust, Trust::FakeMatch)
}

/// Lines of the form `measurement = "hex"`. Comments and blank lines are skipped.
#[must_use]
pub fn pinned_measurements(text: &str) -> Vec<[u8; 48]> {
    let mut found = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(rest) = line.strip_prefix("measurement") else {
            continue;
        };
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        if let Ok(measurement) = hex_decode_48(value) {
            found.push(measurement);
        }
    }
    found
}

fn parse_fake(report: &[u8]) -> Option<([u8; 48], [u8; 64])> {
    if report.len() != FAKE_MAGIC.len() + 48 + 64 || !report.starts_with(FAKE_MAGIC) {
        return None;
    }
    let measurement = report[FAKE_MAGIC.len()..FAKE_MAGIC.len() + 48]
        .try_into()
        .ok()?;
    let data = report[FAKE_MAGIC.len() + 48..].try_into().ok()?;
    Some((measurement, data))
}

#[cfg(test)]
mod tests {
    use super::{Trust, fake_report, judge, pinned_measurements, report_data, shares_allowed};

    #[test]
    fn empty_is_dev_only_and_a_pinned_fake_can_take_shares() {
        let spki = [9u8; 8];
        let nonce = b"client-nonce";
        let expected = report_data(&spki, nonce);
        assert_eq!(judge(&[], &expected, None), Trust::DevOnly);
        assert!(!shares_allowed(Trust::DevOnly));
        let measurement = [1u8; 48];
        let report = fake_report(&measurement, &expected);
        assert_eq!(judge(&report, &expected, None), Trust::DevOnly);
        assert_eq!(
            judge(&report, &expected, Some(&measurement)),
            Trust::FakeMatch
        );
        assert!(shares_allowed(Trust::FakeMatch));
        assert_eq!(
            judge(&[0u8; 32], &expected, Some(&measurement)),
            Trust::Unverified
        );
        assert!(!shares_allowed(Trust::Unverified));
    }

    #[test]
    fn measurements_file_skips_comments() {
        let text = "# note\nmeasurement = \"not-hex\"\n";
        assert_eq!(pinned_measurements(text), Vec::<[u8; 48]>::new());
        let measurement = "11".repeat(48);
        let text = format!("measurement = \"{measurement}\"\n");
        assert_eq!(pinned_measurements(&text).len(), 1);
    }
}
