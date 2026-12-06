//! Celestial body identities, catalogue names and legacy physical conventions.

use crate::{
    distant_bodies::NeptuneMoon, jupiter_moons::JupiterMoon, mars_moons::MarsMoon,
    saturn_moons::SaturnMoon, uranus_moons::UranusMoon,
};

/// Celestial bodies available to analytic scenes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneBody {
    /// Earth, using WGS84 geographic latitude.
    #[default]
    Earth,
    /// Earth’s Moon, using the analytic ELP82B ephemeris.
    Moon,
    /// Mercury.
    Mercury,
    /// Venus, using the legacy spherical model and retrograde rotation.
    Venus,
    /// Mars.
    Mars,
    /// Jupiter (System III orientation).
    Jupiter,
    /// Saturn, with its flattened surface and ring system.
    Saturn,
    /// Uranus.
    Uranus,
    /// Neptune.
    Neptune,
    /// A natural satellite of Saturn.
    SaturnMoon(SaturnMoon),
    /// A natural satellite of Mars.
    MarsMoon(MarsMoon),
    /// Pluto.
    Pluto,
    /// Pluto’s moon Charon.
    Charon,
    /// A natural satellite of Neptune.
    NeptuneMoon(NeptuneMoon),
    /// A natural satellite of Uranus.
    UranusMoon(UranusMoon),
    /// A natural satellite of Jupiter.
    JupiterMoon(JupiterMoon),
    /// The Sun.
    Sun,
}

impl SceneBody {
    /// All 34 named celestial targets in the 1.6.2 analytic catalogue.
    pub fn all() -> impl Iterator<Item = Self> {
        [
            Self::Sun,
            Self::Mercury,
            Self::Venus,
            Self::Earth,
            Self::Moon,
            Self::Mars,
            Self::MarsMoon(MarsMoon::Phobos),
            Self::MarsMoon(MarsMoon::Deimos),
            Self::Jupiter,
            Self::Saturn,
            Self::Uranus,
            Self::Neptune,
            Self::NeptuneMoon(NeptuneMoon::Triton),
            Self::NeptuneMoon(NeptuneMoon::Nereid),
            Self::Pluto,
            Self::Charon,
        ]
        .into_iter()
        .chain(JupiterMoon::ALL.into_iter().map(Self::JupiterMoon))
        .chain(SaturnMoon::ALL.into_iter().map(Self::SaturnMoon))
        .chain(UranusMoon::ALL.into_iter().map(Self::UranusMoon))
    }

    pub(crate) fn period_days(self) -> f64 {
        match self {
            Self::Sun => 0.,
            Self::Mercury => 87.969,
            Self::Venus => 224.701,
            Self::Earth => 365.256,
            Self::Moon => 27.321661,
            Self::Mars => 686.980,
            Self::Jupiter => 4332.589,
            Self::Saturn => 10759.22,
            Self::Uranus => 30685.4,
            Self::Neptune => 60189.,
            Self::Pluto => 90465.,
            Self::Charon => 6.38723,
            Self::MarsMoon(m) => [0.31891023, 1.2624407][m as usize],
            Self::JupiterMoon(m) => [1.769137786, 3.551181041, 7.15455296, 16.6890184][m as usize],
            Self::SaturnMoon(m) => [
                0.942421813,
                1.370217855,
                1.887802160,
                2.736914742,
                4.517500436,
                15.94542068,
                79.3301825,
                21.2766088,
                550.48,
            ][m as usize],
            Self::UranusMoon(m) => {
                [1.41347925, 2.52037935, 4.1441772, 8.7058717, 13.4632389][m as usize]
            }
            Self::NeptuneMoon(m) => [5.8768541, 360.13619][m as usize],
        }
    }

    /// The conventional Xplanet NAIF catalogue number for this physical body.
    pub fn naif_id(self) -> i32 {
        match self.name() {
            "Sun" => 10,
            "Mercury" => 199,
            "Venus" => 299,
            "Earth" => 399,
            "Moon" => 301,
            "Mars" => 499,
            "Phobos" => 401,
            "Deimos" => 402,
            "Jupiter" => 599,
            "Io" => 501,
            "Europa" => 502,
            "Ganymede" => 503,
            "Callisto" => 504,
            "Saturn" => 699,
            "Mimas" => 601,
            "Enceladus" => 602,
            "Tethys" => 603,
            "Dione" => 604,
            "Rhea" => 605,
            "Titan" => 606,
            "Hyperion" => 607,
            "Iapetus" => 608,
            "Phoebe" => 609,
            "Uranus" => 799,
            "Miranda" => 705,
            "Ariel" => 701,
            "Umbriel" => 702,
            "Titania" => 703,
            "Oberon" => 704,
            "Neptune" => 899,
            "Triton" => 801,
            "Nereid" => 802,
            "Pluto" => 999,
            "Charon" => 901,
            _ => unreachable!("all SceneBody variants have a NAIF ID"),
        }
    }

    /// The conventional body name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Earth => "Earth",
            Self::Moon => "Moon",
            Self::Venus => "Venus",
            Self::Mercury => "Mercury",
            Self::Mars => "Mars",
            Self::Jupiter => "Jupiter",
            Self::Saturn => "Saturn",
            Self::Uranus => "Uranus",
            Self::Neptune => "Neptune",
            Self::SaturnMoon(moon) => moon.name(),
            Self::MarsMoon(moon) => moon.name(),
            Self::Pluto => "Pluto",
            Self::Charon => "Charon",
            Self::NeptuneMoon(moon) => moon.name(),
            Self::UranusMoon(moon) => moon.name(),
            Self::JupiterMoon(moon) => moon.name(),
            Self::Sun => "Sun",
        }
    }
    /// Longitude multiplier from the body's geographic convention to the
    /// texture and projection convention used by 1.6.2.
    pub fn flip(self) -> f64 {
        match self {
            Self::Mercury
            | Self::Mars
            | Self::Jupiter
            | Self::Saturn
            | Self::Neptune
            | Self::JupiterMoon(_)
            | Self::SaturnMoon(_)
            | Self::MarsMoon(_)
            | Self::NeptuneMoon(_) => -1.0,
            Self::Earth
            | Self::Moon
            | Self::Venus
            | Self::Uranus
            | Self::UranusMoon(_)
            | Self::Sun
            | Self::Pluto
            | Self::Charon => 1.0,
        }
    }
}
