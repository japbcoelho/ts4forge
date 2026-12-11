//! Wire projections from TS4SimRipper's Proto/{FileSerialization,Outfits,S4Common,
//! PersistenceBlobs,SimObjectAttributes,Sims,Exchange}.cs. Keep nested ID lists
//! distinct: outfit IDs are fixed-width, while traits and shifts are varints.

use prost::Message;

#[derive(Clone, PartialEq, Message)]
pub(crate) struct SaveGame {
    #[prost(message, repeated, tag = "4")]
    pub neighborhoods: Vec<Neighborhood>,
    #[prost(message, repeated, tag = "5")]
    pub households: Vec<Household>,
    #[prost(message, repeated, tag = "6")]
    pub sims: Vec<SimData>,
    #[prost(message, repeated, tag = "7")]
    pub zones: Vec<Zone>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct Neighborhood {
    #[prost(fixed64, tag = "1")]
    pub id: u64,
    #[prost(string, tag = "3")]
    pub name: String,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct Household {
    #[prost(fixed64, tag = "2")]
    pub id: u64,
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(fixed64, tag = "4")]
    pub home_zone: u64,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct Zone {
    #[prost(fixed64, tag = "1")]
    pub id: u64,
    #[prost(fixed64, tag = "10")]
    pub neighborhood: u64,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct SimData {
    #[prost(fixed64, tag = "1")]
    pub id: u64,
    #[prost(fixed64, tag = "2")]
    pub zone: u64,
    #[prost(fixed64, tag = "4")]
    pub household_id: u64,
    #[prost(string, tag = "5")]
    pub first_name: String,
    #[prost(string, tag = "6")]
    pub last_name: String,
    #[prost(uint32, tag = "7")]
    pub gender: u32,
    #[prost(uint32, tag = "8")]
    pub age: u32,
    #[prost(uint64, tag = "10")]
    pub tone: u64,
    #[prost(string, tag = "12")]
    pub physique: String,
    #[prost(bytes = "vec", tag = "18")]
    pub facial: Vec<u8>,
    #[prost(message, optional, tag = "21")]
    pub outfits: Option<Outfits>,
    #[prost(string, tag = "22")]
    pub household_name: String,
    #[prost(message, optional, tag = "30")]
    pub attributes: Option<Attributes>,
    #[prost(uint32, tag = "38")]
    pub outfit_type: u32,
    #[prost(uint32, tag = "39")]
    pub outfit_index: u32,
    #[prost(uint32, tag = "60")]
    pub species: u32,
    #[prost(message, optional, tag = "63")]
    pub pelt: Option<Pelt>,
    #[prost(float, tag = "67")]
    pub tone_shift: f32,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct Attributes {
    #[prost(message, optional, tag = "10")]
    pub traits: Option<VarIds>,
    #[prost(message, optional, tag = "17")]
    pub occult: Option<OccultTracker>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct OccultTracker {
    #[prost(uint32, tag = "2")]
    pub current: u32,
    #[prost(message, repeated, tag = "3")]
    pub forms: Vec<Form>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct Form {
    #[prost(uint32, tag = "1")]
    pub kind: u32,
    #[prost(string, tag = "11")]
    pub physique: String,
    #[prost(bytes = "vec", tag = "12")]
    pub facial: Vec<u8>,
    #[prost(uint64, tag = "16")]
    pub tone: u64,
    #[prost(message, optional, tag = "21")]
    pub outfits: Option<Outfits>,
    #[prost(float, tag = "22")]
    pub tone_shift: f32,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct Facial {
    #[prost(uint64, repeated, tag = "1")]
    pub sculpts: Vec<u64>,
    #[prost(message, repeated, tag = "2")]
    pub face: Vec<Modifier>,
    #[prost(message, repeated, tag = "3")]
    pub body: Vec<Modifier>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct Modifier {
    #[prost(uint64, tag = "1")]
    pub key: u64,
    #[prost(float, tag = "2")]
    pub amount: f32,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct Outfits {
    #[prost(message, repeated, tag = "1")]
    pub outfits: Vec<OutfitData>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct OutfitData {
    #[prost(uint32, tag = "2")]
    pub category: u32,
    #[prost(message, optional, tag = "5")]
    pub parts: Option<FixedIds>,
    #[prost(message, optional, tag = "7")]
    pub slots: Option<BodyTypes>,
    #[prost(message, optional, tag = "12")]
    pub shifts: Option<VarIds>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct FixedIds {
    #[prost(fixed64, repeated, tag = "1")]
    pub ids: Vec<u64>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct VarIds {
    #[prost(uint64, repeated, tag = "1")]
    pub ids: Vec<u64>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct BodyTypes {
    #[prost(uint32, repeated, tag = "1")]
    pub ids: Vec<u32>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct Pelt {
    #[prost(message, repeated, tag = "1")]
    pub layers: Vec<Layer>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct Layer {
    #[prost(uint64, tag = "1")]
    pub id: u64,
    #[prost(uint32, tag = "2")]
    pub color: u32,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct FamilyData {
    #[prost(message, optional, tag = "1")]
    pub account: Option<FamilyAccount>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct FamilyAccount {
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(message, repeated, tag = "6")]
    pub sims: Vec<SimData>,
}
#[derive(Clone, PartialEq, Message)]
pub(crate) struct TrayMetadata {
    #[prost(uint32, tag = "2")]
    pub kind: u32,
    #[prost(string, tag = "4")]
    pub name: String,
}
