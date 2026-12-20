# OpenIDEA 0.1.42 browser-test fixtures

These files are used only by the local test host. The plugin uses the bridge injected by OpenIDEA.

- [frame-bridge.js](https://github.com/l0ng-ai/openidea/blob/v0.1.42/src/features/plugins/views/frame-bridge.js) is an unmodified copy of the frame-side messaging API.
- [csp.txt](https://github.com/l0ng-ai/openidea/blob/v0.1.42/src-tauri/src/plugin_web.rs) contains the value of `HTML_CSP`, extracted from the Rust string with line continuations removed.
- [LICENSE](LICENSE) and [NOTICE](NOTICE) are the upstream Apache 2.0 license and notice.

When updating these fixtures, keep them at the same OpenIDEA tag and update the test workbench adapter in `tests/host.mjs` for any API changes.
