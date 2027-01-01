#!/usr/bin/env bash
# Owner executes explicitly only after approval. No key creation or settings mutation.
set +x
set -euo pipefail
[[ -t 0 && -t 1 && $# -eq 3 ]] || { echo 'Interactive owner terminal, existing keystore, alias and independent public fingerprint required.' >&2; exit 1; }
REPO='SpaceCorps/space-browser'; ENVIRONMENT='android-release'
KEYSTORE="$(realpath "$1")"; KEY_ALIAS="$2"; CERT="$3"
[[ -f "$KEYSTORE" && -n "$KEY_ALIAS" && "$CERT" =~ ^[0-9a-f]{64}$ ]]
# Base64 value must fit GitHub environment secret limit; do not print key contents.
size=$(wc -c < "$KEYSTORE"); (( size>0 && ((size+2)/3)*4<=49152 ))
# Require an existing protected environment and approved tag-only deployment policy.
gh api "repos/$REPO" | jq -e '.private==false and .permissions.admin==true' >/dev/null
gh api "repos/$REPO/environments/$ENVIRONMENT" | jq -e '.name=="android-release" and .can_admins_bypass==false and .deployment_branch_policy.custom_branch_policies==true and any((.protection_rules // [])[]; .type=="required_reviewers" and (.reviewers|length)>0)' >/dev/null
gh api "repos/$REPO/environments/$ENVIRONMENT/deployment-branch-policies" | jq -e '.total_count==1 and .branch_policies[0].type=="tag" and .branch_policies[0].name=="v*"' >/dev/null
# This is first-time provisioning, never overwrite a durable signing identity.
existing_secrets=$(gh secret list --repo "$REPO" --env "$ENVIRONMENT" --json name)
existing_variables=$(gh variable list --repo "$REPO" --env "$ENVIRONMENT" --json name)
repo_secrets=$(gh secret list --repo "$REPO" --json name)
repo_variables=$(gh variable list --repo "$REPO" --json name)
jq -e 'type=="array" and all(.[]; (.name|type)=="string" and (.name|test("^ANDROID_RELEASE_(KEYSTORE_BASE64|STORE_PASSWORD|KEY_PASSWORD|KEY_ALIAS)$")|not))' <<< "$repo_secrets" >/dev/null || { echo 'Repository-wide signer secret would violate environment isolation.' >&2; exit 1; }
jq -e 'type=="array" and all(.[]; (.name|type)=="string" and .name!="ANDROID_RELEASE_CERT_SHA256")' <<< "$repo_variables" >/dev/null || { echo 'Repository-wide fingerprint would violate environment isolation.' >&2; exit 1; }
jq -e 'type=="array" and all(.[]; (.name|type)=="string" and (.name|test("^ANDROID_RELEASE_(KEYSTORE_BASE64|STORE_PASSWORD|KEY_PASSWORD|KEY_ALIAS)$")|not))' <<< "$existing_secrets" >/dev/null || { echo 'Existing or unreadable release secret ledger; stop and inspect with administrator.' >&2; exit 1; }
jq -e 'type=="array" and all(.[]; (.name|type)=="string" and .name!="ANDROID_RELEASE_CERT_SHA256")' <<< "$existing_variables" >/dev/null || { echo 'Existing or unreadable release fingerprint ledger; stop and inspect with administrator.' >&2; exit 1; }
trap 'unset SB_STORE_PASSWORD SB_KEY_PASSWORD KEY_ALIAS' EXIT
read -r -s -p 'Keystore password (not displayed): ' SB_STORE_PASSWORD; printf '\n'
read -r -s -p 'Private key password (not displayed): ' SB_KEY_PASSWORD; printf '\n'
[[ -n "$SB_STORE_PASSWORD" && -n "$SB_KEY_PASSWORD" ]]
export SB_STORE_PASSWORD SB_KEY_PASSWORD
actual=$(keytool -exportcert -storepass:env SB_STORE_PASSWORD -keystore "$KEYSTORE" -alias "$KEY_ALIAS" | sha256sum | cut -d' ' -f1)
[[ "$actual" == "$CERT" ]] || { echo 'Independent certificate fingerprint mismatch.' >&2; exit 1; }
# Certificate-request generation proves private-key access without modifying or copying the keystore.
keytool -certreq -storepass:env SB_STORE_PASSWORD -keypass:env SB_KEY_PASSWORD -keystore "$KEYSTORE" -alias "$KEY_ALIAS" -file /dev/null >/dev/null
# Only public identity is echoed. Do not grant publication implicitly.
printf 'Matching public certificate: %s\nProtected destination: %s/%s\n' "$CERT" "$REPO" "$ENVIRONMENT"
read -r -p 'Confirm verified recoverable offline backups and explicitly enter PROVISION: ' consent
[[ "$consent" == PROVISION ]] || exit 1
# Stream only over the authorized GH connection. Never place passwords in tool arguments.
base64 -w0 < "$KEYSTORE" | gh secret set ANDROID_RELEASE_KEYSTORE_BASE64 --repo "$REPO" --env "$ENVIRONMENT"
printf '%s' "$SB_STORE_PASSWORD" | gh secret set ANDROID_RELEASE_STORE_PASSWORD --repo "$REPO" --env "$ENVIRONMENT"
printf '%s' "$SB_KEY_PASSWORD" | gh secret set ANDROID_RELEASE_KEY_PASSWORD --repo "$REPO" --env "$ENVIRONMENT"
printf '%s' "$KEY_ALIAS" | gh secret set ANDROID_RELEASE_KEY_ALIAS --repo "$REPO" --env "$ENVIRONMENT"
gh variable set ANDROID_RELEASE_CERT_SHA256 --body "$CERT" --repo "$REPO" --env "$ENVIRONMENT"
unset SB_STORE_PASSWORD SB_KEY_PASSWORD KEY_ALIAS
printf 'Provisioning request completed. Verify the protected environment and secret names; no release was triggered.\n'
