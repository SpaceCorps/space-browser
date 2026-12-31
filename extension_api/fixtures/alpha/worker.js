globalThis.received = [];
globalThis.changes = [];
chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
    received.push([message, sender.id]);
    if (message.defer) {
        globalThis.replyLater = sendResponse;
        return true;
    }
    sendResponse({answer: message.ask + 1, sender: sender.id});
});
chrome.storage.onChanged.addListener((changeset, area) => changes.push([changeset, area]));
