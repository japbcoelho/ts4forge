//! Shared identifiers used by every ts4forge crate.
//! Values ported from TS4SimRipper `Enums.cs` (CmarNYC-Tools, GPLv3, commit 862a329).

use serde::{Deserialize, Serialize};
use std::fmt;

/// Type-Group-Instance key of one resource inside a DBPF package.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ResourceKey {
    pub rtype: u32,
    pub group: u32,
    pub instance: u64,
}

impl ResourceKey {
    pub const fn new(rtype: u32, group: u32, instance: u64) -> Self {
        Self { rtype, group, instance }
    }
}

impl fmt::Display for ResourceKey {
    /// `TTTTTTTT:GGGGGGGG:IIIIIIIIIIIIIIII` (upper-case hex), the s4pe convention.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:08X}:{:08X}:{:016X}", self.rtype, self.group, self.instance)
    }
}

impl std::str::FromStr for ResourceKey {
    type Err = KeyParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let p: Vec<&str> = s.split(|c| c == ':' || c == '-' || c == '!').collect();
        if p.len() != 3 {
            return Err(KeyParseError(s.to_string()));
        }
        let h32 = |x: &str| u32::from_str_radix(x.trim_start_matches("0x"), 16).map_err(|_| KeyParseError(s.to_string()));
        let h64 = |x: &str| u64::from_str_radix(x.trim_start_matches("0x"), 16).map_err(|_| KeyParseError(s.to_string()));
        Ok(Self { rtype: h32(p[0])?, group: h32(p[1])?, instance: h64(p[2])? })
    }
}

#[derive(Debug, thiserror::Error)]
#[error("bad resource key `{0}` (want TTTTTTTT:GGGGGGGG:IIIIIIIIIIIIIIII hex)")]
pub struct KeyParseError(pub String);

/// Resource type ids (`ResourceTypes` in Enums.cs, plus string tables and thumbnails).
pub mod rtype {
    pub const BLEND_GEOMETRY: u32 = 0x067C_AA11;
    pub const CASP: u32 = 0x034A_EECB;
    pub const RLE2: u32 = 0x3453_CF95;
    pub const RLES: u32 = 0xBA85_6C78;
    pub const DDS: u32 = 0x00B2_D882;
    pub const DDS_UNCOMPRESSED: u32 = 0xB6C8_B6A0;
    pub const BONE_DELTA: u32 = 0x0355_E0A6;
    pub const DEFORMER_MAP: u32 = 0xDB43_E069;
    pub const HOTSPOT_CONTROL: u32 = 0x8B18_FF6E;
    pub const GEOM: u32 = 0x015A_1849;
    pub const LRLE: u32 = 0x2BC0_4EDF;
    pub const NAME_MAP: u32 = 0x0166_038C;
    pub const SIM_MODIFIER: u32 = 0xC5F6_763E;
    pub const CAS_PRESET: u32 = 0xEAA3_2ADD;
    pub const SCULPT: u32 = 0x9D1A_B874;
    pub const THUMBNAIL: u32 = 0x5B28_2D45;
    pub const CAS_THUMBNAIL: u32 = 0x3C1A_F1F2;
    pub const TONE: u32 = 0x0354_796A;
    pub const PELT_LAYER: u32 = 0x26AF_8338;
    pub const RIG: u32 = 0x8EAF_13DE;
    pub const REGION_MAP: u32 = 0xAC16_FBEC;
    pub const TUNING1: u32 = 0xF3AB_FF3C;
    pub const TUNING2: u32 = 0x03B3_3DDF;
    pub const STBL: u32 = 0x2205_57DA;
    pub const PNG_IMAGE: u32 = 0x2F7D_0004;
}

/// Age and gender bit flags (`AgeGender` in Enums.cs). A CAS part carries several bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AgeGender(pub u32);

impl AgeGender {
    pub const NONE: Self = Self(0);
    pub const BABY: Self = Self(0x0001);
    pub const TODDLER: Self = Self(0x0002);
    pub const CHILD: Self = Self(0x0004);
    pub const TEEN: Self = Self(0x0008);
    pub const YOUNG_ADULT: Self = Self(0x0010);
    pub const ADULT: Self = Self(0x0020);
    pub const ELDER: Self = Self(0x0040);
    pub const INFANT: Self = Self(0x0080);
    pub const MALE: Self = Self(0x1000);
    pub const FEMALE: Self = Self(0x2000);
    pub const AGE_MASK: u32 = 0x00FF;
    pub const GENDER_MASK: u32 = 0x3000;

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
    pub const fn age(self) -> Self {
        Self(self.0 & Self::AGE_MASK)
    }
    pub const fn gender(self) -> Self {
        Self(self.0 & Self::GENDER_MASK)
    }
}

impl std::ops::BitOr for AgeGender {
    type Output = Self;
    fn bitor(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
}

/// Single age of one Sim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Age {
    Baby,
    Infant,
    Toddler,
    Child,
    Teen,
    YoungAdult,
    Adult,
    Elder,
}

impl Age {
    pub const fn flag(self) -> AgeGender {
        match self {
            Age::Baby => AgeGender::BABY,
            Age::Infant => AgeGender::INFANT,
            Age::Toddler => AgeGender::TODDLER,
            Age::Child => AgeGender::CHILD,
            Age::Teen => AgeGender::TEEN,
            Age::YoungAdult => AgeGender::YOUNG_ADULT,
            Age::Adult => AgeGender::ADULT,
            Age::Elder => AgeGender::ELDER,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Gender {
    Male,
    Female,
}

impl Gender {
    pub const fn flag(self) -> AgeGender {
        match self {
            Gender::Male => AgeGender::MALE,
            Gender::Female => AgeGender::FEMALE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u32)]
pub enum Species {
    Human = 1,
    Dog = 2,
    Cat = 3,
    LittleDog = 4,
    Fox = 5,
    Horse = 6,
}

impl Species {
    pub fn from_u32(v: u32) -> Option<Self> {
        Some(match v {
            1 => Self::Human,
            2 => Self::Dog,
            3 => Self::Cat,
            4 => Self::LittleDog,
            5 => Self::Fox,
            6 => Self::Horse,
            _ => return None,
        })
    }
}

/// CAS body type (slot) of a part (`BodyType` in Enums.cs). Stored as the raw u32 so new game
/// values and mod values survive; `name()` gives the known name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BodyType(pub u32);

macro_rules! body_types {
    ($($name:ident = $v:expr),* $(,)?) => {
        impl BodyType {
            $(pub const $name: Self = Self($v);)*
            /// Known name (Enums.cs spelling, e.g. "Hair", "TattooArmLowerLeft"), None for unknown values.
            pub fn name(self) -> Option<&'static str> {
                match self.0 { $($v => Some(paste_name(stringify!($name))),)* _ => None }
            }
            /// Parse a name case-insensitively, with or without underscores ("hair", "TATTOO_ARM_LOWER_LEFT").
            pub fn from_name(s: &str) -> Option<Self> {
                let want: String = s.chars().filter(|c| *c != '_' && *c != '-').collect::<String>().to_ascii_lowercase();
                $( if stringify!($name).replace('_', "").to_ascii_lowercase() == want { return Some(Self::$name); } )*
                None
            }
            pub const ALL_KNOWN: &'static [BodyType] = &[$(Self::$name),*];
        }
    };
}

/// SCREAMING_CASE -> CamelCase for display.
fn paste_name(s: &'static str) -> &'static str {
    // Names are interned once per call site; leaking a handful of short strings is fine.
    let camel: String = s.split('_').map(|w| {
        let mut c = w.chars();
        match c.next() { Some(f) => f.to_string() + &c.as_str().to_ascii_lowercase(), None => String::new() }
    }).collect();
    Box::leak(camel.into_boxed_str())
}

body_types! {
    ALL = 0, HAT = 1, HAIR = 2, HEAD = 3, FACE = 4, BODY = 5, TOP = 6, BOTTOM = 7, SHOES = 8,
    ACCESSORIES = 9, EARRINGS = 0x0A, GLASSES = 0x0B, NECKLACE = 0x0C, GLOVES = 0x0D,
    BRACELET_LEFT = 0x0E, BRACELET_RIGHT = 0x0F, LIP_RING_LEFT = 0x10, LIP_RING_RIGHT = 0x11,
    NOSE_RING_LEFT = 0x12, NOSE_RING_RIGHT = 0x13, BROW_RING_LEFT = 0x14, BROW_RING_RIGHT = 0x15,
    RING_INDEX_LEFT = 0x16, RING_INDEX_RIGHT = 0x17, RING_THIRD_LEFT = 0x18, RING_THIRD_RIGHT = 0x19,
    RING_MID_LEFT = 0x1A, RING_MID_RIGHT = 0x1B, FACIAL_HAIR = 0x1C, LIPSTICK = 0x1D, EYESHADOW = 0x1E,
    EYELINER = 0x1F, BLUSH = 0x20, FACEPAINT = 0x21, EYEBROWS = 0x22, EYECOLOR = 0x23, SOCKS = 0x24,
    MASCARA = 0x25, FOREHEAD_CREASE = 0x26, FRECKLES = 0x27, DIMPLE_LEFT = 0x28, DIMPLE_RIGHT = 0x29,
    TIGHTS = 0x2A, MOLE_LEFT_LIP = 0x2B, MOLE_RIGHT_LIP = 0x2C, TATTOO_ARM_LOWER_LEFT = 0x2D,
    TATTOO_ARM_UPPER_LEFT = 0x2E, TATTOO_ARM_LOWER_RIGHT = 0x2F, TATTOO_ARM_UPPER_RIGHT = 0x30,
    TATTOO_LEG_LEFT = 0x31, TATTOO_LEG_RIGHT = 0x32, TATTOO_TORSO_BACK_LOWER = 0x33,
    TATTOO_TORSO_BACK_UPPER = 0x34, TATTOO_TORSO_FRONT_LOWER = 0x35, TATTOO_TORSO_FRONT_UPPER = 0x36,
    MOLE_LEFT_CHEEK = 0x37, MOLE_RIGHT_CHEEK = 0x38, MOUTH_CREASE = 0x39, SKIN_OVERLAY = 0x3A, FUR = 0x3B,
    EARS = 0x3C, TAIL = 0x3D, NOSE_COLOR = 0x3E, SECONDARY_EYE_COLOR = 0x3F, OCCULT_BROW = 0x40,
    OCCULT_EYE_SOCKET = 0x41, OCCULT_EYE_LID = 0x42, OCCULT_MOUTH = 0x43, OCCULT_LEFT_CHEEK = 0x44,
    OCCULT_RIGHT_CHEEK = 0x45, OCCULT_NECK_SCAR = 0x46, SKIN_DETAIL_SCAR = 0x47, SKIN_DETAIL_ACNE = 0x48,
    FINGERNAILS = 0x49, TOENAILS = 0x4A, HAIR_COLOR = 0x4B, UNKNOWN1 = 0x4C, UNKNOWN2 = 0x4D,
    BODY_HAIR_ARM = 0x4E, BODY_HAIR_LEG = 0x4F, BODY_HAIR_TORSO_FRONT = 0x50, BODY_HAIR_TORSO_BACK = 0x51,
    BODY_SCAR_ARM_LEFT = 0x52, BODY_SCAR_ARM_RIGHT = 0x53, BODY_SCAR_TORSO_FRONT = 0x54,
    BODY_SCAR_TORSO_BACK = 0x55, BODY_SCAR_LEG_LEFT = 0x56, BODY_SCAR_LEG_RIGHT = 0x57, UNKNOWN3 = 0x58,
    TEEN_ACNE = 0x59, UNKNOWN4 = 0x5A, BIRTHMARK_FACE = 0x5B, BIRTHMARK_TORSO_BACK = 0x5C,
    BIRTHMARK_TORSO_FRONT = 0x5D, BIRTHMARK_ARMS = 0x5E, MOLE_FACE = 0x5F, MOLE_CHEST_UPPER = 0x60,
    MOLE_BACK_UPPER = 0x61, BIRTHMARK_LEGS = 0x62, STRETCH_MARKS_FRONT = 0x63, STRETCH_MARKS_BACK = 0x64,
    SADDLE = 0x65, BRIDLE = 0x66, REINS = 0x67, BLANKET = 0x68, SKIN_DETAIL_HOOF_COLOR = 0x69,
    HAIR_MANE = 0x6A, HAIR_TAIL = 0x6B, HAIR_FORELOCK = 0x6C, HAIR_FEATHERS = 0x6D, HORN = 0x6E,
    TAIL_BASE = 0x6F, BIRTHMARK_OCCULT = 0x70, TATTOO_HEAD = 0x71, WINGS = 0x72, HEAD_DECO = 0x73,
    SKIN_SPECULARITY = 0x74,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u32)]
pub enum OutfitCategory {
    Everyday = 0,
    Formal = 1,
    Athletic = 2,
    Sleep = 3,
    Party = 4,
    Nude = 5,
    Career = 6,
    Situation = 7,
    Uniform = 8,
    Swimwear = 9,
    HotWeather = 10,
    ColdWeather = 11,
}

impl OutfitCategory {
    pub fn from_u32(v: u32) -> Option<Self> {
        use OutfitCategory::*;
        Some(match v {
            0 => Everyday, 1 => Formal, 2 => Athletic, 3 => Sleep, 4 => Party, 5 => Nude,
            6 => Career, 7 => Situation, 8 => Uniform, 9 => Swimwear, 10 => HotWeather, 11 => ColdWeather,
            _ => return None,
        })
    }
}

/// FNV hashes used for names (bones, STBL keys, sculpt names). Same as FNV.cs.
pub mod fnv {
    pub fn fnv32(s: &str) -> u32 {
        let mut h: u32 = 0x811C_9DC5;
        for b in s.to_ascii_lowercase().bytes() {
            h = h.wrapping_mul(0x0100_0193) ^ b as u32;
        }
        h
    }
    pub fn fnv64(s: &str) -> u64 {
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        for b in s.to_ascii_lowercase().bytes() {
            h = h.wrapping_mul(0x0000_0100_0000_01B3) ^ b as u64;
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_roundtrip() {
        let k = ResourceKey::new(rtype::CASP, 0, 0x0000_0000_0001_2345);
        assert_eq!(k.to_string().parse::<ResourceKey>().unwrap(), k);
    }
    #[test]
    fn body_type_names() {
        assert_eq!(BodyType::HAIR.name(), Some("Hair"));
        assert_eq!(BodyType::from_name("tattoo_arm_lower_left"), Some(BodyType::TATTOO_ARM_LOWER_LEFT));
        assert_eq!(BodyType(0x999).name(), None);
    }
}
