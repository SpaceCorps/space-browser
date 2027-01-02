# Owned tracker host policy

Space Browser refuses this small independently selected measurement-host table by default, before DNS or transport on page requests and each redirect, including eligible stylesheet and raster requests. It is not a comprehensive ad blocker, anti-fingerprinting system or first-party tracker classifier. A site may intentionally collect measurements through an otherwise allowed server. Ordinary URL queries and shared CDNs remain unchanged. No browsing history, remote filtering, runtime data parsing, rule downloads or user-specific telemetry are introduced.

The canonical data file is [tracker-hosts.tsv](tracker-hosts.tsv): exact host or dedicated suffix family, canonical ASCII lowercase hostname and reviewed evidence ID. A suffix includes the name itself and dot-delimited subdomains only. Exact entries do not include subdomains. A direct, explicitly selected collector still refuses. Android rejects trailing-dot hosts via its existing public URL policy; Rust compares DNS root dot variants without changing the destination. The built-in policy is applied after existing URL/scope checks and before DNS, without relaxing CSP, TLS, IP, cookie/credential or resource limits.

## Evidence (reviewed 2027-01-02)

| ID | Official evidence and scope |
|---|---|
| google | [Google tag verification](https://developers.google.com/tag-platform/gtagjs) identifies Analytics request destinations. Only google-analytics.com is a suffix family; analytics.google.com also serves the product dashboard and is not blocked by this table. |
| mixpanel | [Ingestion API](https://docs.mixpanel.com/reference/ingestion-api), [Browser SDK](https://docs.mixpanel.com/docs/tracking-methods/sdks/javascript) and [changelog](https://docs.mixpanel.com/changelogs) identify the four exact regional/JS ingestion hosts; no whole brand-domain block. |
| amplitude | [Browser SDK delivery](https://www.amplitude.com/docs/sdks/analytics/browser/browser-sdk-2/data-delivery) and [HTTP API](https://www.amplitude.com/docs/apis/analytics/http-api-quickstart) identify two actual event hosts. The product dashboard, other API hosts and CDN are not denied by this rule table. |
| segment | [Tracking API](https://www.twilio.com/docs/segment/connections/sources/catalog/libraries/server/http-api) and [Regional Segment](https://www.twilio.com/docs/segment/guides/regional-segment) identify the exact US and EU event hosts. No blanket brand or CDN deny. |
| datadog | [RUM setup, supported SDK endpoints](https://docs.datadoghq.com/real_user_monitoring/setup/#supported-endpoints-for-sdk-domains) documents these seven commercial regional browser intake hosts. This privacy-first policy also blocks their legitimate user-experience/log telemetry endpoints, not the general dashboard, configuration/quota subdomains or regulated federal endpoints. |

The table is written independently from official vendor service documentation, not copied from a third-party blocklist. No proprietary or other licensed filter dataset is bundled.

## Updating

Keep rows ordered by kind, hostname and evidence ID, duplicate-free and strictly ASCII. Max 64 KiB source, 512 exact + 16 suffix rows, 253 bytes/host, normal DNS label syntax and an ASCII-letter start to the final label (a deliberately conservative restriction excluding noncanonical IPv4-number forms). The checker requires explicit reviewed suffix zones and refuses overlapping entries. Evidence IDs must refer to the table above. Future changes require a reviewed provenance update, regression fixtures for mixed service/dashboard/CDN cases, and normal release gates. Do not fetch a list while browsing or silently add broad first-party exceptions.

From the repository root, offline:

```sh
python3 -m unittest discover -s privacy -p 'test_*.py'
python3 privacy/check_tracker_hosts.py --check
python3 privacy/check_tracker_hosts.py --emit rust
python3 privacy/check_tracker_hosts.py --emit java
```

The last two commands print deterministic source regions only; no file changes. Copy reviewed generated regions into the existing marked sections of network/src/lib.rs and android/java/tech/spacecorps/browser/SafeHttps.java, then check exact bytes. Never edit generated table rows independently. Runtime matching is static binary search for exact hosts and a small bounded dot-label suffix scan; the test corpus compares 100,000 synthetic host decisions against an independent linear reference and records elapsed time and host-string bytes (not total browser RAM or performance marketing). No tracker endpoint is called by these tests.
