//! Local time zone of the machine that runs imgstow, used where an original
//! carries no time zone of its own (file modification times).

use jiff::tz::TimeZone;
use time::{OffsetDateTime, UtcOffset};

/// The instant expressed in the system time zone, with the offset that applied
/// at that instant (daylight saving time included). Falls back to UTC when the
/// system time zone cannot be determined.
pub fn to_local(at: OffsetDateTime) -> OffsetDateTime {
    in_zone(&TimeZone::system(), at)
}

pub(crate) fn in_zone(zone: &TimeZone, at: OffsetDateTime) -> OffsetDateTime {
    let offset = jiff::Timestamp::from_second(at.unix_timestamp())
        .ok()
        .map(|ts| zone.to_offset(ts).seconds())
        .and_then(|seconds| UtcOffset::from_whole_seconds(seconds).ok())
        .unwrap_or(UtcOffset::UTC);
    at.to_offset(offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn applies_the_offset_valid_at_the_instant() {
        let zurich = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        let winter = in_zone(&zurich, datetime!(2026-12-16 08:52:05 UTC));
        assert_eq!(winter.offset(), UtcOffset::from_hms(1, 0, 0).unwrap());
        assert_eq!((winter.hour(), winter.minute()), (9, 52));
        let summer = in_zone(&zurich, datetime!(2026-07-01 08:00:00 UTC));
        assert_eq!(summer.offset(), UtcOffset::from_hms(2, 0, 0).unwrap());
        assert_eq!(
            summer.unix_timestamp(),
            datetime!(2026-07-01 08:00:00 UTC).unix_timestamp()
        );
    }
}
