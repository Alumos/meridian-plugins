# meridian-plugins：仓库约定

## 结构与构建

- Cargo 工作区：`template`、`xtask`、`shared/*`、`plugins/*`。插件编译目标 `wasm32-wasip2`，工具链由 `rust-toolchain.toml` 固定；
- `cargo xtask build|package [--base-url URL]`：编译 / 打包。`package` 会同时重写 `dist/index.json` 和根目录 `index.json`；
- 宿主机若配置了 sccache 之类的 `RUSTC_WRAPPER`，编译 wasm 前要清空它（`mise.toml` 已设置 `RUSTC_WRAPPER=""`）；
- 检查：`cargo fmt --all --check`、`cargo clippy --workspace --exclude xtask --target wasm32-wasip2 -- -D warnings`、`cargo clippy -p xtask -- -D warnings`、`cargo test --workspace`（原生运行）。

- 公开 BT 站的搜索插件共用 `shared/bt-search`：站点只实现 `Site::search`，返回 `Release` 列表，设置项、请求、取种子换磁力和接口导出都在共享模块里。改动它要提高所有用到它的插件的 `version`；
- 站点不统计做种数时，`seeders` 必须留空，不能写 0：Meridian 自动下载会跳过做种数为 0 的资源。`published` 直接给 RSS 的日期或 RFC 3339，站点写本地时间时要补上时区。

## 发布

- 推送到 `main` 后，`.github/workflows/release.yml` 会把插件包上传到 Release `packages`，并提交新的 `index.json`；
- 根目录的 `index.json` 只能由 CI 生成。本地联调用 `--base-url http://127.0.0.1:<port>/dist` 打包，提交前必须用默认地址重新运行一次 `cargo xtask package`，否则索引里会留下本地地址；
- 改动插件就提高它的 `version`：Meridian 按 semver 判断更新，相同版本号的包不会被当作更新。

## 接口

- `wit/meridian-plugin.wit` 与 Meridian 仓库的 `crates/meridian-plugin-sdk/wit/meridian-plugin.wit` 保持一致，以 Meridian 为准，改动时两边同步；
- 1.x 只做向后兼容的增加。插件若用到新接口，要把 `min_meridian_version` 设为首个提供它的 Meridian 版本。

## 授权

- 每个插件单独授权：`plugins/<name>/LICENSE` 加 `plugin.toml` 的 `license`；
- `plugins/media-cover` 是 GPL-3.0-only（移植自 wio-ki/MoviePilot-Plugins，见 `NOTICE`）。它只通过插件市场分发，不能嵌入闭源的 Meridian；
- `assets/` 里的第三方文件（如字体）必须允许再分发，并在该目录 README 写明来源与授权。

## 插件开发

- 与宿主无关的逻辑写成普通模块并原生测试，宿主胶水放在 `#[cfg(target_arch = "wasm32")]` 里；
- 完整指南：`docs/developing.md`。
