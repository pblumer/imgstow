//! Stable identifiers. IDs are UUIDv7 (time ordered) and never derived from
//! file names, paths or content hashes.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use utoipa::ToSchema;
use uuid::Uuid;

macro_rules! id_type {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
        #[serde(transparent)]
        #[schema(value_type = String, format = Uuid)]
        pub struct $name(Uuid);

        impl $name {
            /// Creates a new, random, time-ordered identifier.
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            pub fn as_uuid(&self) -> &Uuid {
                &self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.as_hyphenated().fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(s).map(Self)
            }
        }

        impl From<Uuid> for $name {
            fn from(value: Uuid) -> Self {
                Self(value)
            }
        }
    };
}

id_type!(LibraryId, "Identifier of a library.");
id_type!(
    StorageRootId,
    "Identifier of a storage root (a referenced folder, later a bucket prefix)."
);
id_type!(
    AssetId,
    "Identifier of a logical asset, independent of its physical copies."
);
id_type!(
    LocationId,
    "Identifier of one physical copy (file or object) of an asset."
);
id_type!(JobId, "Identifier of a durable background job.");
id_type!(TagId, "Identifier of a tag within a library.");
id_type!(AlbumId, "Identifier of an album or album folder.");
id_type!(SmartAlbumId, "Identifier of a smart album (a saved rule).");
id_type!(ImportId, "Identifier of an import (plan and copy of a source folder).");
id_type!(UploadId, "Identifier of a browser upload (files staged for an import).");
id_type!(ExportId, "Identifier of a metadata export.");
id_type!(
    TransferId,
    "Identifier of a transfer: media copied or moved to other storage (ADR 0049)."
);
id_type!(EditVariantId, "Identifier of an edit variant of an asset.");
id_type!(EditPresetId, "Identifier of an edit preset.");
id_type!(UserId, "Identifier of a server account (ADR 0054).");
id_type!(SessionId, "Identifier of a signed-in session of an account (ADR 0054).");
id_type!(ShareLinkId, "Identifier of a share link of an album (ADR 0057).");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_roundtrip_and_are_time_ordered() {
        let a = AssetId::new();
        let b = AssetId::new();
        assert!(a <= b, "UUIDv7 must be monotonic within a process");
        let parsed: AssetId = a.to_string().parse().unwrap();
        assert_eq!(a, parsed);
    }
}
