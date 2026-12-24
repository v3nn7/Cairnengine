//! Editor tooling: projects, pak archives, crypto containers, profilers, savestates, updates.

pub mod agent_presence;
pub mod asset_db;
pub mod benchmark_runner;
pub mod cepak_crypto;
pub mod crash_handler;
pub mod diagnostic_dump;
pub mod glb;
pub mod managed_authoring;
pub mod mod_loader;
pub mod next_48_async_asset_import;
pub mod next_50_project_export;
pub mod pak;
pub mod pak_builder;
pub mod profiler;
pub mod project;
pub mod project_settings;
pub mod replay;
pub mod save_system;
pub mod stat_block;
pub mod undo_delta;
pub mod undo_history;
pub mod updater;

pub use cepak_crypto::{
    CARIN_MAGIC, CEPAK_MAGIC, CarinProjectBundle, CepakArchive, CepakError, KDF_ITERATIONS,
    NONCE_LEN, SALT_LEN, TAG_LEN, aes256_ctr_xor, chacha20_block, chacha20_poly1305_open,
    chacha20_poly1305_seal, derive_key_from_passphrase, derive_miasma_key, hchacha20, hmac_sha256,
    open_container, os_random_bytes, poly1305_tag, seal_container, seal_container_with_nonces,
    sha256, xchacha20_poly1305_open, xchacha20_poly1305_seal,
};
pub use pak::PakArchive;
pub use profiler::{Profiler, ScopeSample};
pub use project::{
    PROJECT_MANIFEST_FILENAME, ProjectManifest, ProjectTemplate, ScriptLanguage,
    init_project_git_repo, set_project_git_remote,
};
pub use updater::{DEFAULT_UPDATE_MANIFEST_URL, UpdateManifest, UpdateStatus, check_for_updates};
