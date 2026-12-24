//! Live TV channels served to the Flutter panel.
//!
//! The catalogue is the Reezn channel database (thousands of channels, each
//! with several sources). It is cached on disk and kept in memory so opening
//! a channel does not download it again.

use crate::reezn_live;

/// One playable source of a channel.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LiveTvSource {
    pub label: String,
    pub url: String,
    pub ua: String,
    pub referer: String,
    pub cookies: String,
    pub clear_key_id: String,
    pub clear_key_val: String,
}

/// A television channel and all of its sources.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LiveTvChannel {
    pub id: String,
    pub name: String,
    pub category: String,
    pub logo: String,
    pub origin: String,
    pub network: String,
    pub network_logo: String,
    pub ua: String,
    pub referer: String,
    pub epg_id: String,
    pub iptv_org_id: String,
    pub clear_key_id: String,
    pub clear_key_val: String,
    pub is_radio: bool,
    pub sources: Vec<LiveTvSource>,
}

/// The whole catalogue, with the orders published by the service.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LiveTvCatalogue {
    pub updated: String,
    pub updated_at: i64,
    pub revision: i64,
    pub categories: Vec<String>,
    pub network_order: Vec<String>,
    pub country_order: Vec<String>,
    pub channels: Vec<LiveTvChannel>,
}

/// Live TV catalogue. `cached` reads the last saved copy, without network.
pub async fn live_tv_catalogue(cached: bool) -> anyhow::Result<LiveTvCatalogue> {
    reezn_live::catalogue(cached).await
}
