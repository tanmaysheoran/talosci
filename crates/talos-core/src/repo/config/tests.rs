use super::*;
use crate::cas::ChunkSource;
use crate::repo::TalosRepo;

#[test]
fn gpu_backend_config_keys_validate_normalize_and_unset() {
    let key = "compute.backend";
    let mut repo = RepoConfig::default();
    let mut global = GlobalConfig::default();
    assert_eq!(repo.get_key(key).unwrap(), None);
    assert_eq!(global.get_key(key).unwrap(), None);

    repo.set_key("compute.gpu", "false").unwrap();
    repo.set_key(key, " VuLkAn ").unwrap();
    global.set_key(key, "CUDA").unwrap();
    assert!(repo.set_key(key, "metal").is_err());
    assert!(global.set_key(key, "true").is_err());
    assert_eq!(repo.get_key(key).unwrap().as_deref(), Some("vulkan"));
    assert_eq!(global.get_key(key).unwrap().as_deref(), Some("cuda"));
    assert_eq!(repo.compute.gpu, Some(false));
    assert_eq!(global.compute.gpu, None);

    assert!(repo.unset_key(key).unwrap());
    assert!(global.unset_key(key).unwrap());
    assert!(!repo.unset_key(key).unwrap());
    assert!(!global.unset_key(key).unwrap());
    assert_eq!(repo.get_key(key).unwrap(), None);
    assert_eq!(global.get_key(key).unwrap(), None);
    assert_eq!(repo.compute.gpu, Some(false));
    assert!(!toml::to_string(&repo).unwrap().contains("backend"));
    assert!(!toml::to_string(&global).unwrap().contains("[compute]"));
}

#[test]
fn gpu_backend_toml_and_compute_precedence() {
    let mut repo = RepoConfig::default();
    let empty_global = GlobalConfig::default();
    assert_eq!(
        repo.compute_preferences(&empty_global),
        (None, GpuBackend::Cuda)
    );

    let global: GlobalConfig =
        toml::from_str("[compute]\nbackend = 'VuLKan'\ngpu = false").unwrap();
    assert_eq!(
        repo.compute_preferences(&global),
        (Some(false), GpuBackend::Vulkan)
    );
    assert!(toml::to_string(&global)
        .unwrap()
        .contains("backend = \"vulkan\""));

    repo.set_key("compute.gpu", "true").unwrap();
    assert_eq!(
        repo.compute_preferences(&global),
        (Some(true), GpuBackend::Vulkan)
    );
    let repo: RepoConfig = toml::from_str("[compute]\nbackend = 'CuDa'").unwrap();
    assert_eq!(
        repo.compute_preferences(&global),
        (Some(false), GpuBackend::Cuda)
    );
    assert!(toml::to_string(&repo)
        .unwrap()
        .contains("backend = \"cuda\""));

    let invalid = "[compute]\nbackend = 'metal'";
    assert!(toml::from_str::<RepoConfig>(invalid).is_err());
    assert!(toml::from_str::<GlobalConfig>(invalid).is_err());
}

#[test]
fn gpu_backend_mesh_settings_and_dispatch_preferences() {
    let root = tempfile::tempdir().unwrap();
    let mut repo = TalosRepo::init(root.path(), true).unwrap();
    repo.configure_mesh_backend(Some(true), true, false, Some(GpuBackend::Vulkan))
        .unwrap();
    assert_eq!(repo.chunks().gpu_backend(), GpuBackend::Vulkan);
    assert_eq!(repo.chunks().gpu_preference(), Some(true));
    assert_eq!(repo.chunks().cuda_preference(), Some(false));
    repo.configure_mesh(Some(false), false, true).unwrap();
    assert_eq!(repo.config().compute.backend, Some(GpuBackend::Vulkan));

    let mut repo = TalosRepo::open(root.path()).unwrap();
    assert_eq!(repo.chunks().gpu_backend(), GpuBackend::Vulkan);
    assert_eq!(repo.chunks().gpu_preference(), Some(false));
    assert!(!repo.config().codec.ugrid);
    assert!(repo.config().codec.polymesh_delta);
    repo.set_gpu_preference(true);
    assert_eq!(repo.chunks().gpu_preference(), Some(true));
    assert_eq!(repo.chunks().cuda_preference(), Some(false));

    repo.config_set("compute.backend", "cuda", false).unwrap();
    assert_eq!(repo.chunks().gpu_backend(), GpuBackend::Cuda);
    assert_eq!(repo.chunks().cuda_preference(), Some(true));
    assert_eq!(repo.config().compute.gpu, Some(false));

    repo.configure_mesh_backend(None, true, true, None).unwrap();
    let reopened = TalosRepo::open(root.path()).unwrap();
    assert_eq!(reopened.config().compute.backend, None);
    assert_eq!(reopened.config().compute.gpu, None);
    assert!(reopened.config().codec.ugrid);
    assert!(reopened.config().codec.polymesh_delta);
}

#[test]
fn opt_in_codecs_default_off_in_older_repos() {
    let config: RepoConfig = toml::from_str("[codec.mesh]\nenabled = false").unwrap();
    assert!(!config.codec.polymesh_delta);
    assert!(!config.codec.ugrid);
    assert!(!config.codec.mesh.enabled);
    assert_eq!(config.codec.adaptive_scope(), AdaptiveScope::Qualified);
}

#[test]
fn codec_flags_are_independent_and_reversible() {
    let keys = ["codec.ugrid", "codec.polymesh_delta"];
    let mut config = RepoConfig::default();
    assert!(!toml::to_string(&config).unwrap().contains("adaptive"));
    for key in keys {
        assert_eq!(config.get_key(key).unwrap().as_deref(), Some("false"));
        assert!(config.set_key(key, "yes").is_err());
        config.set_key(key, "true").unwrap();
        let saved: RepoConfig = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        for other in keys {
            let expected = (other == key).to_string();
            assert_eq!(saved.get_key(other).unwrap(), Some(expected), "{other}");
        }
        assert!(config.unset_key(key).unwrap());
        assert!(!config.unset_key(key).unwrap());
    }
    assert!(config.get_key("codec.unknown").is_err());
    assert!(config.set_key("codec.unknown", "true").is_err());
    assert!(config.unset_key("codec.unknown").is_err());
}

#[test]
fn adaptive_storage_is_automatic_unless_it_is_set() {
    let key = "codec.adaptive";
    let mut config = RepoConfig::default();
    assert!(!toml::to_string(&config).unwrap().contains("adaptive"));
    for (value, scope) in [
        ("false", AdaptiveScope::None),
        ("true", AdaptiveScope::All),
        ("auto", AdaptiveScope::Qualified),
    ] {
        config.set_key(key, value).unwrap();
        let saved: RepoConfig = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(saved.get_key(key).unwrap().as_deref(), Some(value));
        assert_eq!(saved.codec.adaptive_scope(), scope);
        assert_eq!(config.unset_key(key).unwrap(), value != "auto");
        assert_eq!(config.get_key(key).unwrap().as_deref(), Some("auto"));
    }
    assert!(config.set_key(key, "yes").is_err());
}

#[test]
fn author_resolution_order() {
    let mut repo = RepoConfig::default();
    repo.repo.default_author = "legacy-dev".into();
    let mut global = GlobalConfig::default();

    assert_eq!(
        repo.resolve_author(&global, None, Some("osuser")),
        "legacy-dev"
    );

    global.set_key("user.name", "Ada Lovelace").unwrap();
    assert_eq!(
        repo.resolve_author(&global, None, Some("osuser")),
        "Ada Lovelace"
    );

    global.set_key("user.email", "ada@example.com").unwrap();
    assert_eq!(
        repo.resolve_author(&global, None, Some("osuser")),
        "Ada Lovelace <ada@example.com>"
    );

    repo.set_key("user.email", "ada@motorsport.org").unwrap();
    assert_eq!(
        repo.resolve_author(&global, None, Some("osuser")),
        "Ada Lovelace <ada@motorsport.org>"
    );

    repo.set_key("user.name", "A. Lovelace").unwrap();
    assert_eq!(
        repo.resolve_author(&global, None, Some("osuser")),
        "A. Lovelace <ada@motorsport.org>"
    );

    assert_eq!(
        repo.resolve_author(&global, Some("CI Bot <ci@x.com>"), Some("osuser")),
        "CI Bot <ci@x.com>"
    );

    let mut bare = RepoConfig::default();
    bare.repo.default_author = "".into();
    let empty_global = GlobalConfig::default();
    assert_eq!(
        bare.resolve_author(&empty_global, None, Some("osuser")),
        "osuser"
    );
    assert_eq!(bare.resolve_author(&empty_global, None, None), "engineer");
}

#[test]
fn validation_rejects_bad_name_and_email() {
    assert!(validate_user_name("").is_err());
    assert!(validate_user_name("   ").is_err());
    assert!(validate_user_name("Ada <bad>").is_err());
    assert!(validate_user_name("Ada\nLovelace").is_err());
    assert_eq!(
        validate_user_name("  Ada Lovelace  ").unwrap(),
        "Ada Lovelace"
    );

    assert!(validate_user_email("not-an-email").is_err());
    assert!(validate_user_email("ada @example.com").is_err());
    assert!(validate_user_email("@example.com").is_err());
    assert!(validate_user_email("ada@").is_err());
    assert_eq!(
        validate_user_email("ada@example.com").unwrap(),
        "ada@example.com"
    );
}

#[test]
fn lock_owner_prefers_email_and_recognizes_legacy_owner() {
    let mut repo = RepoConfig::default();
    repo.repo.default_author = "tanmay".into();
    let mut global = GlobalConfig::default();
    global.set_key("user.name", "Tanmay").unwrap();
    global.set_key("user.email", "tanmay@example.com").unwrap();

    assert_eq!(
        repo.resolve_lock_owner(&global, None, Some("tanmay")),
        "tanmay@example.com"
    );
    assert!(repo.owns_lock(&global, None, Some("tanmay"), "tanmay@example.com"));
    assert!(repo.owns_lock(&global, None, Some("tanmay"), "tanmay"));
    assert!(!repo.owns_lock(&global, None, Some("tanmay"), "other@example.com"));
}
