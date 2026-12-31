use semver::Version;
use space_browser_updater::{Channel, GitHub, digest, parse_digest};
fn main() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async{
  let gh=GitHub::new().expect("bounded official HTTPS");
  let current=Version::parse("0.0.9").unwrap();
  assert!(gh.check(&current,Channel::Stable,None).await.expect("stable API").is_none(),"stable channel must not receive preview");
  let release=gh.check(&current,Channel::DeveloperPreview,None).await.expect("preview API").expect("public developer preview");
  assert_eq!(release.tag,"v0.1.0");
  let bytes=gh.download_verified_bytes(&release,&current,Channel::DeveloperPreview).await.expect("actual signed setup byte download and SHA manifest verification");
  assert_eq!(digest(&bytes),parse_digest("d56daf2b4c0d6bec7abcc684f1d90352a6e0bc1a67b5b297ec4077d7e06133ff").unwrap());
  println!("Actual official preview lookup, stable exclusion, bounded GitHub CDN redirect, SHA manifest and immutable Setup bytes verified; no installer executed.");
 });
}
