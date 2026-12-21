use super::*;

#[test]
fn opt_in_codecs_default_off_in_older_repos() {
    let config: RepoConfig = toml::from_str("[codec.mesh]\nenabled = false").unwrap();
    assert!(!config.codec.polymesh_delta);
    assert!(!config.codec.ugrid);
    assert!(!config.codec.mesh.enabled);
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
