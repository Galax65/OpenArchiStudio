//! Offline finish tiles. Keys are permanent. A different image needs a new key.
use super::{OnceLock, Picture};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishTile {
    Clinker01,
    Birch01,
    Oak01,
    Walnut01,
    Ash01,
    Terrazzo01,
}

impl FinishTile {
    const ALL: [Self; 6] = [Self::Clinker01, Self::Birch01, Self::Oak01, Self::Walnut01, Self::Ash01, Self::Terrazzo01];

    fn source(self) -> (&'static str, &'static [u8]) {
        match self {
            Self::Clinker01 => ("clinker-01", include_bytes!("../../assets/finishes/clinker.jpg")),
            Self::Birch01 => ("birch-01", include_bytes!("../../assets/finishes/birch.jpg")),
            Self::Oak01 => ("oak-01", include_bytes!("../../assets/finishes/oak.jpg")),
            Self::Walnut01 => ("walnut-01", include_bytes!("../../assets/finishes/walnut.jpg")),
            Self::Ash01 => ("ash-01", include_bytes!("../../assets/finishes/ash.jpg")),
            Self::Terrazzo01 => ("terrazzo-01", include_bytes!("../../assets/finishes/terrazzo.jpg")),
        }
    }

    /// Cache the content ID with the compressed image. Decoding still waits for first use.
    fn entry(self) -> &'static (String, Picture) {
        static CACHE: [OnceLock<(String, Picture)>; FinishTile::ALL.len()] = [const { OnceLock::new() }; FinishTile::ALL.len()];
        CACHE[self as usize].get_or_init(|| {
            let (name, bytes) = self.source();
            // These fixed-size tiles are compiled into the binary. No external
            // bytes or dimensions are accepted through a catalogue key.
            let picture =
                Picture { name: name.into(), png: std::sync::Arc::new(bytes.to_vec()), pixels: super::Pixels::later((1024, 1024)) };
            (picture.id(), picture)
        })
    }

    pub fn picture(self) -> &'static Picture {
        &self.entry().1
    }

    pub fn id(self) -> &'static str {
        &self.entry().0
    }
}

impl Picture {
    pub(crate) fn finish_tile(&self) -> Option<FinishTile> {
        FinishTile::ALL.into_iter().find(|tile| self.name() == tile.source().0 && self == tile.picture())
    }
}
