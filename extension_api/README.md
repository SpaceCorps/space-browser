# Extension runtime API foundation

This isolated crate is a bounded host implementation of the first useful
Chrome extension APIs, against the actual installed MV3 registry and exact
installed generation. It is not a general extension runner or a Chrome Web
Store compatibility claim.

- Runtime-local asynchronous message requests, real event fanout, explicit
  recipient response/decline and first-response-wins, timeout, context retirement.
- Extension-local storage: get (null/string/array/object defaults), set, remove,
  clear, real change events. Storage permission is verified by the registry
  at every relevant boundary. 10 MiB JSON-value-plus-key quota per installation,
  32 MiB aggregate plus conservative 64 MiB retained storage charge; request,
  payload (64 KiB request / 128 KiB framed event), context, queue, event, graph-depth and per-turn budgets also apply.
  Oversized results or fanout fail explicitly, without partial storage mutation.
- Host-only snapshot bytes and validated atomic restore with exact registry
  installation epoch. Retains data across runtime replacement and permission
  changes; uninstall/reinstall cannot resurrect old data. The registry does
  not yet persist authoritative installation epochs across process restarts,
  so this uses an OS-random process scope to reject snapshots from another process, even if numerical epochs repeat, and does **not** claim durable restored browser-profile storage across
  reconstruction of the installed registry. A future host persists both.
- Extension ID comes only from the actual current approved registry key.
  A runtime is tied to the exact opaque installed Registry identity; foreign registry calls are rejected before pruning or advancing time. Context tokens bind one runtime and trusted document generation, are not
  serialized to JS, and stale/foreign contexts cannot access storage or
  settle another namespace's request. Ordinary content-script attachment remains denied; only the separately admitted original fixture Worlds path is enabled with the opt-in feature. Service worker contexts require the manifest declaration. No external messages, native messaging,
  cookies, browser credentials, host files, page network, tabs API or broad
  extension permissions are provided. No internet access or downloaded code.
- Original synthetic MV3 fixture sources only. The actual existing
  QuickJS fixture realm binds the queue to callback-based
  chrome.runtime.sendMessage/onMessage and chrome.storage.local and
  chrome.storage.onChanged. Callback completions are delivered by host drain,
  not inline; runtime.lastError is scoped to the callback. A listener can
  sendResponse immediately or return true and respond in a later trusted turn.
  The current audited fixture Realm deliberately poisons pending Promise jobs;
  Promise APIs are explicitly unsupported here, not emulated. A separately
  reviewed bounded microtask pump is required before Promise-mode support.
  No native browser/release integration and no untrusted script execution.

## Upstream API reference

- [Chrome runtime API](https://developer.chrome.com/docs/extensions/reference/api/runtime)
- [Chrome storage API](https://developer.chrome.com/docs/extensions/reference/api/storage)
- [Chrome message passing concepts](https://developer.chrome.com/docs/extensions/develop/concepts/messaging)

Fixture tests use original synthetic script/data and local package folders.
No Chromium source/assets, extensions from the store, external profiles or
credentials are used. Standard hosted Ubuntu CI only, not the native release.

## Admitted Worlds bridge

The opt-in `trusted-fixture` feature exposes only a host-owned typed
`Binding`: installs the tested callback dispatch in the exact trusted
fixture Realm and current context, polls one actual event within a
bounded turn, and retires the context on drop/poisoned callback/identity
failure. Contexts include the trusted Worlds host namespace in addition
to frame/navigation. The ordinary attach still rejects content scripts;
the separately admitted method is for the Worlds host only after its
opaque original-fixture approval, and independently checks exact current
registry/digest/matching top-level idle script declarations. Actual Worlds
integration does not expose a raw context, install/download route or web
page capability. Storage namespace is omitted when permission is absent.
No Promise execution or real browser extension compatibility is claimed.
