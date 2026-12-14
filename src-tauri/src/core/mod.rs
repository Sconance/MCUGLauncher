//! 启动器核心业务逻辑。

pub mod avatar;
pub mod data_source_probe;
pub(crate) mod external_auth;
pub mod file_download;
pub(crate) mod forge;
pub mod game_launch;
pub mod game_sources;
pub(crate) mod instance_files;
pub(crate) mod instance_mods;
pub mod java_install;
pub mod java_runtime;
pub(crate) mod launch_profile;
mod loader_install;
pub(crate) mod local_files;
pub(crate) mod meta_loader;
pub(crate) mod microsoft;
pub mod mod_sources;
pub(crate) mod modrinth_pack;
pub mod neoforge;
pub(crate) mod paths;
pub(crate) mod saves;
pub mod server_ping;
pub(crate) mod skin_export;
pub mod vanilla_download;
pub mod vanilla_install;
pub mod wiki_themes;
