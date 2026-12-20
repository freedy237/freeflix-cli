//! Python bridge for the FreeFlix Rust core (PyO3).
//!
//! Experimental and opt-in: the Python TUI enables it with
//! `FREEFLIX_RUST_ENGINE=1`. Functions return JSON strings for the complex
//! types; the Python adapter maps them to the existing `scraping.objects`
//! classes. On any error the TUI falls back to its Python implementation.

use std::fmt::Display;
use std::sync::{Arc, OnceLock};

use freeflix_core::{Player, Slot, SlotMode, ANIME_SAMA_SIGNED_SENTINEL};
use freeflix_http::WreqHttpClient;
use freeflix_sources::anime_sama::AnimeSama;
use freeflix_sources::coflix::Coflix;
use freeflix_sources::french_stream::FrenchStream;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use serde::Serialize;
use tokio::runtime::Runtime;

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::new().expect("tokio runtime"))
}

fn error<E: Display>(err: E) -> PyErr {
    PyRuntimeError::new_err(err.to_string())
}

fn source(origin: &str) -> PyResult<AnimeSama> {
    let http = WreqHttpClient::new().map_err(error)?;
    Ok(AnimeSama::new(Arc::new(http), origin))
}

fn to_json<T: Serialize>(value: &T) -> PyResult<String> {
    serde_json::to_string(value).map_err(error)
}

#[pyfunction]
fn anime_sama_search(query: &str, origin: &str) -> PyResult<String> {
    let source = source(origin)?;
    let results = runtime().block_on(source.search(query)).map_err(error)?;
    to_json(&results)
}

#[pyfunction]
fn anime_sama_series(url: &str, origin: &str) -> PyResult<String> {
    let source = source(origin)?;
    let series = runtime().block_on(source.series(url)).map_err(error)?;
    to_json(&series)
}

#[pyfunction]
fn anime_sama_season(url: &str, origin: &str) -> PyResult<String> {
    let source = source(origin)?;
    let season = runtime().block_on(source.season(url)).map_err(error)?;
    to_json(&season)
}

#[pyfunction]
fn anime_sama_resolve_signed(
    season_url: &str,
    episode: u32,
    lecteur: u32,
    origin: &str,
) -> PyResult<String> {
    let source = source(origin)?;
    let player = Player {
        name: format!("Lecteur {lecteur}"),
        url: ANIME_SAMA_SIGNED_SENTINEL.to_string(),
        language: String::new(),
        headers: Vec::new(),
        slot: Some(Slot {
            ep: episode,
            lecteur,
            mode: SlotMode::Sign,
            season_url: season_url.to_string(),
            ..Default::default()
        }),
    };
    let resolved = runtime()
        .block_on(source.resolve_player(&player))
        .map_err(error)?;
    Ok(resolved.url)
}

#[pyfunction]
fn coflix_search(query: &str, origin: &str) -> PyResult<String> {
    let http = WreqHttpClient::new().map_err(error)?;
    let source = Coflix::new(Arc::new(http), origin);
    let results = runtime().block_on(source.search(query)).map_err(error)?;
    to_json(&results)
}

#[pyfunction]
fn coflix_content(url: &str, origin: &str) -> PyResult<String> {
    let http = WreqHttpClient::new().map_err(error)?;
    let source = Coflix::new(Arc::new(http), origin);
    let content = runtime().block_on(source.content(url)).map_err(error)?;
    to_json(&content)
}

#[pyfunction]
fn coflix_season(url: &str, origin: &str) -> PyResult<String> {
    let http = WreqHttpClient::new().map_err(error)?;
    let source = Coflix::new(Arc::new(http), origin);
    let season = runtime().block_on(source.season(url)).map_err(error)?;
    to_json(&season)
}

#[pyfunction]
fn coflix_episode(url: &str, origin: &str) -> PyResult<String> {
    let http = WreqHttpClient::new().map_err(error)?;
    let source = Coflix::new(Arc::new(http), origin);
    let episode = runtime().block_on(source.episode(url)).map_err(error)?;
    to_json(&episode)
}

#[pyfunction]
fn french_stream_search(query: &str, page: u32, origin: &str) -> PyResult<String> {
    let http = WreqHttpClient::new().map_err(error)?;
    let source = FrenchStream::new(Arc::new(http), origin);
    let page = runtime()
        .block_on(source.search_page(query, page))
        .map_err(error)?;
    to_json(&page)
}

#[pyfunction]
fn french_stream_content(url: &str, origin: &str) -> PyResult<String> {
    let http = WreqHttpClient::new().map_err(error)?;
    let source = FrenchStream::new(Arc::new(http), origin);
    let content = runtime().block_on(source.content(url)).map_err(error)?;
    to_json(&content)
}

#[pyfunction]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[pymodule]
fn freeflix_engine(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(anime_sama_search, m)?)?;
    m.add_function(wrap_pyfunction!(anime_sama_series, m)?)?;
    m.add_function(wrap_pyfunction!(anime_sama_season, m)?)?;
    m.add_function(wrap_pyfunction!(anime_sama_resolve_signed, m)?)?;
    m.add_function(wrap_pyfunction!(coflix_search, m)?)?;
    m.add_function(wrap_pyfunction!(coflix_content, m)?)?;
    m.add_function(wrap_pyfunction!(coflix_season, m)?)?;
    m.add_function(wrap_pyfunction!(coflix_episode, m)?)?;
    m.add_function(wrap_pyfunction!(french_stream_search, m)?)?;
    m.add_function(wrap_pyfunction!(french_stream_content, m)?)?;
    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
