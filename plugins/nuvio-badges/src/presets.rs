//! Verified community badge pack presets sourced from nuviobadges.com.

/// Resolved pack name and upstream JSON manifest URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackPreset {
    pub id: &'static str,
    pub display_name: &'static str,
    pub url: &'static str,
}

pub const PRESETS: &[PackPreset] = &[
    PackPreset {
        id: "xperience_prism",
        display_name: "Xperience Prism",
        url: "https://xperience-app.com/badges/7e2dd228-b40c-411a-8e7f-6706ff778f25.json",
    },
    PackPreset {
        id: "xperience_aurora",
        display_name: "Xperience Aurora",
        url: "https://xperience-app.com/badges/4e78abe1-5d0f-4486-b93e-d62cc0b3513c.json",
    },
    PackPreset {
        id: "xperience_pulse",
        display_name: "Xperience Pulse",
        url: "https://xperience-app.com/badges/0e074cdb-6827-48e5-b77e-8b464aa7ebd2.json",
    },
    PackPreset {
        id: "xperience_onyx",
        display_name: "Xperience Onyx",
        url: "https://xperience-app.com/badges/b022fc91-e821-454d-84a2-8892d935e72a.json",
    },
    PackPreset {
        id: "xperience_ghost",
        display_name: "Xperience Ghost",
        url: "https://xperience-app.com/badges/8f506d1f-bad1-472e-8229-f1d43bc7cb74.json",
    },
    PackPreset {
        id: "fr_glass",
        display_name: "FR Glass",
        url: "https://raw.githubusercontent.com/farizmohd70/FR-Badges/main/badges.json",
    },
    PackPreset {
        id: "fr_neon",
        display_name: "FR Neon",
        url: "https://raw.githubusercontent.com/farizmohd70/FR-Badges/main/badges-neon.json",
    },
    PackPreset {
        id: "fr_solid",
        display_name: "FR Solid",
        url: "https://raw.githubusercontent.com/farizmohd70/FR-Badges/main/badges-solid.json",
    },
    PackPreset {
        id: "fr_light",
        display_name: "FR Light",
        url: "https://raw.githubusercontent.com/farizmohd70/FR-Badges/main/badges-light.json",
    },
    PackPreset {
        id: "fr_icon_dark",
        display_name: "FR Icon Dark",
        url: "https://raw.githubusercontent.com/farizmohd70/FR-Badges/main/badges-icon-dark.json",
    },
    PackPreset {
        id: "kit_cinema",
        display_name: "Kit Cinema",
        url: "https://raw.githubusercontent.com/jyotiprakash101/nuvio-badge-kit/main/cinema.json",
    },
    PackPreset {
        id: "kit_enamel",
        display_name: "Kit Enamel",
        url: "https://raw.githubusercontent.com/jyotiprakash101/nuvio-badge-kit/main/enamel.json",
    },
    PackPreset {
        id: "badger_colored",
        display_name: "Badger Colored",
        url: "https://raw.githubusercontent.com/nobnobz/Omni-Template-Bot-Bid-Raiser/refs/heads/main/Other/fusion-tags-ume-colored.json",
    },
    PackPreset {
        id: "badger_minimalistic",
        display_name: "Badger Minimalistic",
        url: "https://raw.githubusercontent.com/nobnobz/Omni-Template-Bot-Bid-Raiser/refs/heads/main/Other/fusion-tags-ume-minimalistic.json",
    },
];

/// Looks up one of the curated preset packs by `id`.
#[must_use]
pub fn find_preset(id: &str) -> Option<&'static PackPreset> {
    PRESETS.iter().find(|p| p.id == id.trim())
}
