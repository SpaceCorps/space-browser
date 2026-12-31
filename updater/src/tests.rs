use super::*;
fn hex(x: [u8; 32]) -> String {
    x.iter().map(|b| format!("{b:02x}")).collect()
}
fn make(v: &str, preview: bool) -> Value {
    let setup = format!("space-browser-v{v}-windows-x64-setup.exe");
    let sha = hex(digest(b"setup"));
    let manifest = format!(
        "{sha}  {setup}\n{}  space-browser-v{v}-windows-x64.zip\n",
        hex(digest(b"zip"))
    );
    serde_json::json!({"id":10,"tag_name":format!("v{v}"),"draft":false,"prerelease":preview,"assets":[
    {"id":20,"name":setup,"state":"uploaded","size":5,"digest":format!("sha256:{sha}"),"browser_download_url":format!("{REPO}/releases/download/v{v}/{setup}")},
    {"id":21,"name":"SHA256SUMS","state":"uploaded","size":manifest.len(),"digest":format!("sha256:{}",hex(digest(manifest.as_bytes()))),"browser_download_url":format!("{REPO}/releases/download/v{v}/SHA256SUMS")}
    ]})
}
fn pick(v: Vec<Value>, channel: Channel) -> Result<Option<Release>> {
    choose_release(
        &serde_json::to_vec(&v).unwrap(),
        &Version::parse("0.1.0").unwrap(),
        channel,
        None,
    )
}
#[test]
fn channel_monotonic() {
    let a = make("0.1.1", false);
    let b = make("0.1.2", true);
    assert_eq!(
        pick(vec![a.clone(), b.clone()], Channel::Stable)
            .unwrap()
            .unwrap()
            .tag,
        "v0.1.1"
    );
    assert_eq!(
        pick(vec![a, b], Channel::DeveloperPreview)
            .unwrap()
            .unwrap()
            .tag,
        "v0.1.2"
    );
    assert!(
        pick(
            vec![make("0.1.0", false), make("0.0.9", false)],
            Channel::DeveloperPreview
        )
        .unwrap()
        .is_none()
    )
}
#[test]
fn exact_names_host_id_manifest() {
    let mut a = make("0.1.1", true);
    a["assets"][0]["browser_download_url"] = serde_json::json!("https://example.com/evil");
    assert!(pick(vec![a], Channel::DeveloperPreview).is_err());
    let a = make("0.1.1", true);
    let r = pick(vec![a], Channel::DeveloperPreview).unwrap().unwrap();
    let m = format!(
        "{}  {}\n{}  space-browser-v0.1.1-windows-x64.zip\n",
        hex(digest(b"setup")),
        r.setup.name,
        hex(digest(b"zip"))
    );
    assert!(check_manifest(m.as_bytes(), &r).is_ok());
    assert!(check_manifest(b"bad", &r).is_err())
}
#[test]
fn duplicate_oversize_draft() {
    let mut a = make("0.1.1", true);
    let x = a["assets"][0].clone();
    a["assets"].as_array_mut().unwrap().push(x);
    assert!(pick(vec![a], Channel::DeveloperPreview).is_err());
    let mut a = make("0.1.1", true);
    a["assets"][0]["size"] = serde_json::json!(SETUP_MAX + 1);
    assert!(pick(vec![a], Channel::DeveloperPreview).is_err());
    let mut a = make("0.1.1", true);
    a["draft"] = serde_json::json!(true);
    assert!(pick(vec![a], Channel::DeveloperPreview).unwrap().is_none())
}
#[test]
fn redirect_constraints() {
    for bad in [
        "http://release-assets.githubusercontent.com/a",
        "https://evil.github.com/a",
        "https://release-assets.githubusercontent.com.evil/a",
        "https://user@release-assets.githubusercontent.com/a",
        "https://release-assets.githubusercontent.com:8080/a",
    ] {
        assert!(!redirect_allowed(&Url::parse(bad).unwrap()))
    }
    assert!(redirect_allowed(
        &Url::parse("https://release-assets.githubusercontent.com/a").unwrap()
    ))
}
#[test]
fn malformed_tag() {
    for t in [
        "v0.1.1-rc.1",
        "v0.1.1+build",
        "0.1.1",
        "v65536.1.1",
        "v01.1.1",
    ] {
        assert!(parse_tag(t).is_err())
    }
}

#[test]
fn forged_public_release_fields_refused_before_network_or_file_access() {
    let mut r = pick(vec![make("0.1.1", true)], Channel::DeveloperPreview)
        .unwrap()
        .unwrap();
    let current = Version::parse("0.1.0").unwrap();
    assert!(r.validate(&current, Channel::DeveloperPreview).is_ok());
    assert!(r.validate(&current, Channel::Stable).is_err());
    r.setup.name = "../evil.exe".into();
    assert!(r.validate(&current, Channel::DeveloperPreview).is_err());
}
