// Trusted test bootstrap only, never installed into arbitrary web pages.
// Current fixture Realm rejects Promise microtasks, so callback-based Chrome
// APIs are real and async through the host queue; missing callbacks fail clearly.
(() => {
    "use strict";
    const host = globalThis.__spaceExtensionFixtureHost;
    delete globalThis.__spaceExtensionFixtureHost;
    const pending = new Map();
    let lastError;
    const requireCallback = cb => {
        if (typeof cb !== "function") throw new Error("Callback required: Promise APIs not enabled in trusted fixture");
    };
    const callHost = (method, ...args) => {
        const receipt = JSON.parse(method(...args));
        if (!receipt.ok) throw new Error(receipt.error);
        return receipt;
    };
    const request = (op, callback, noValue = false) => {
        requireCallback(callback);
        const receipt = callHost(host.submit, JSON.stringify(op));
        pending.set(receipt.request, { callback, noValue });
    };
    const event = kind => {
        const listeners = new Set();
        return {
            methods: Object.freeze({
                addListener(fn) {
                    if (typeof fn !== "function") throw new TypeError("Listener must be a function");
                    if (listeners.size >= 16 && !listeners.has(fn)) throw new Error("Listener limit");
                    if (listeners.size === 0) callHost(host.listen, kind, true);
                    listeners.add(fn);
                },
                removeListener(fn) {
                    if (listeners.has(fn) && listeners.size === 1) callHost(host.listen, kind, false);
                    listeners.delete(fn);
                },
                hasListener(fn) { return listeners.has(fn); },
                hasListeners() { return listeners.size !== 0; },
            }),
            listeners,
        };
    };
    const onMessage = event("message");
    const onChanged = event("storageChanged");
    const runtime = {
        id: host.id,
        get lastError() { return lastError; },
        sendMessage(message, callback) {
            if (arguments.length !== 2) throw new Error("Only local runtime.sendMessage(message, callback) is supported");
            request({op:"sendMessage", message},callback);
        },
        onMessage: onMessage.methods,
    };
    const local = {
        get(keys, cb) {
            if (typeof keys === "function" && cb === undefined) { cb = keys; keys = null; }
            request({op:"get",keys},cb);
        },
        set(items, cb) { request({op:"set",items},cb,true); },
        remove(keys,cb) { request({op:"remove",keys},cb,true); },
        clear(cb) { request({op:"clear"},cb,true); },
    };
    host.register(evt => {
        if (evt.event === "completed") {
            const entry = pending.get(evt.request);
            if (!entry) throw new Error("Unknown completion");
            pending.delete(evt.request);
            lastError = evt.ok ? undefined : Object.freeze({message:evt.error});
            try {
                if (entry.noValue || !evt.ok) entry.callback();
                else entry.callback(evt.value);
            } finally { lastError = undefined; }
        } else if (evt.event === "storageChanged") {
            for (const listener of [...onChanged.listeners]) listener(evt.changes, evt.area);
        } else if (evt.event === "message") {
            let replied = false;
            let asynchronous = false;
            const respond = value => {
                if (replied) return false;
                const receipt = callHost(host.respond,evt.request,JSON.stringify(value === undefined ? null : value));
                replied = receipt.accepted;
                return replied;
            };
            for (const listener of [...onMessage.listeners]) {
                const result = listener(evt.message,evt.sender,respond);
                if (result === true) asynchronous = true;
            }
            if (!replied && !asynchronous) callHost(host.decline,evt.request);
        }
        return true;
    });
    Object.defineProperty(globalThis,"chrome",{
        configurable:false,writable:false,
        value:Object.freeze(host.hasStorage ? {runtime:Object.freeze(runtime),storage:Object.freeze({local:Object.freeze(local),onChanged:onChanged.methods})} : {runtime:Object.freeze(runtime)})
    });
})();
