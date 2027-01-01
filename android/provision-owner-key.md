# Owner-only Android signer provisioning (not executed by the build)

**Do not run until the actual Android candidate passed emulator validation and the release owner approved durable signing.** Direct APK distribution requires the same stable certificate for future updates. The current repository has no provisioned Android key/environment. No test or Windows signing key is suitable.

1. In a trusted owner-controlled environment, generate a unique strong passphrase in the organization's approved vault. Verify the encrypted keystore destination is outside any Git repository, sync folder, shared workspace or temporary directory. If no approved company Android key exists for this specific package, create one dedicated long-lived identity interactively, for example (choose the actual secure destination yourself):

   ```sh
   keytool -genkeypair -storetype PKCS12 -keystore /owner-controlled/encrypted/space-browser-android.p12 -alias space-browser-android -keyalg RSA -keysize 3072 -validity 10000
   ```

   Use the prompts, not command-line password arguments. A PKCS12 keystore normally uses the same password for private key and store. Keep at least two recoverable encrypted owner-controlled backups and securely retain the password separately. Verify you can retrieve and open a backup before using it. The public certificate fingerprint can be extracted and recorded independently; never send the private keystore or passphrase in chat.

2. An authorized repository admin configures the GitHub Actions environment `android-release` (not repository-wide or organization-wide secrets) to allow selected release **tags** (`v*`), no branch deployments, require an approved reviewer, and disable administrative bypass. Enable prevent-self-review if a separate authorized reviewer is available; otherwise require the owner's explicit review. Confirm there are no same-named organization-level credentials or fallback variables assigned to this repository. Environment approval is not a replacement for reviewing the immutable exact release source. This document does not modify existing tag rules or Windows release settings.

3. Use the existing GitHub CLI on the trusted owner computer. `provision-owner-key.sh` accepts the existing keystore path, alias and independently recorded public fingerprint. It refuses to run outside an interactive terminal, checks the exact public repository and protected environment, refuses to overwrite an existing named secret/variable, confirms the keystore certificate against the expected fingerprint, and asks the owner to explicitly type `PROVISION`. It streams base64 keystore/passwords directly to **environment** secrets over the authorized GitHub CLI connection rather than printing or storing a plaintext file. It does not generate a key, change permissions, or dispatch a workflow. Do not pipe its inputs, run under tracing, or record the terminal. If any step fails after a partial upload, stop and inspect the secret names with the authorized admin; do not generate a second key.

   ```sh
   bash android/provision-owner-key.sh /owner-controlled/encrypted/space-browser-android.p12 space-browser-android <independent-64-lowercase-hex-certificate-sha256>
   ```

4. Once the source is reviewed, all manifests/locks bumped to the new shared release, the Windows release for that exact new tag sealed, and the Android durable credentials configured, dispatch the independent Android release workflow on the exact new tag. Keep `attach_to_existing_release=false` until authorized for attachment; verified publication requires same-tag sealed Windows prerelease, Android certificate continuity, actual signed emulator smoke and attestation. Do not reuse the existing v0.1.1 tag or publish an Android-only numeric version. Retain the previous official Android APK and public signer receipt independently in the release records.

Official references: [Android app signing](https://developer.android.com/studio/publish/app-signing), [GitHub protected environments](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments), [GitHub secrets](https://docs.github.com/en/actions/reference/security/secrets).
