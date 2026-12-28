# Meridian 插件

Meridian 的官方插件仓库。这个仓库同时承担三件事：

- **插件市场的数据源**：Meridian 读取根目录的 `index.json` 列出插件，插件包放在 Release `packages` 里；
- **官方插件合集**：`plugins/` 下每个目录是一个插件；
- **开发范本**：`template/` 是最小可用的插件，第三方开发者可以 fork 本仓库，搭建自己的插件仓库。

## 插件

| 插件 | 说明 | 授权 |
| --- | --- | --- |
| [动态封面](plugins/media-cover) | 用片库里的海报和剧照，为每个媒体库生成静态或 GIF 动态封面，可同步到 Emby / Jellyfin | GPL-3.0-only |
| [蜜柑计划搜索](plugins/mikan-search) | 通过蜜柑计划 RSS 查找动画资源，可按字幕组筛选。 | MIT OR Apache-2.0 |
| [Nyaa](plugins/nyaa-search) | 在 Nyaa 的动画分类里查找资源，可按字幕组筛选。 | MIT OR Apache-2.0 |
| [动漫花园](plugins/dmhy-search) | 在动漫花园查找动画资源，可按字幕组筛选。 | MIT OR Apache-2.0 |
| [ACG.RIP](plugins/acgrip-search) | 在 ACG.RIP 的动画与合集分类里查找资源，可按字幕组筛选。 | MIT OR Apache-2.0 |
| [末日动漫](plugins/acgnx-search) | 在末日动漫资源库查找动画资源，可按字幕组筛选。 | MIT OR Apache-2.0 |
| [萌番组](plugins/bangumi-moe-search) | 在萌番组查找动画资源，可按字幕组筛选。 | MIT OR Apache-2.0 |
| [Transmission 下载](plugins/transmission) | 将资源交给自建 Transmission 下载，并向 Meridian 回报进度。 | MIT OR Apache-2.0 |
| [Bangumi 新番日历](plugins/bangumi-calendar) | 在发现页按星期看正在播出的动画，不需要账号。 | MIT OR Apache-2.0 |
| [流媒体榜单](plugins/streaming-charts) | 在发现页看爱奇艺、腾讯视频、优酷、芒果 TV 和哔哩哔哩的热门剧集、综艺和动漫，不需要账号。 | MIT OR Apache-2.0 |
| [Nuvio 媒体徽章](plugins/nuvio-badges) | 接入 nuviobadges.com 社区风格包与自定义 JSON，为影院已探测影视与剧集展示规格图标。 | MIT |
| [AI 字幕翻译](plugins/subtitle-translate) | 为缺少简体中文的片源补齐字幕：繁体本地转简体，外文字幕交给兼容 OpenAI 协议的模型翻译。 | MIT |
| [RE0 临时通道](plugins/re0-relay) | 经 ETKvNext 的 RE0 中转服务按 TMDb 查找 115 分享和磁力，用 RE0 积分解锁后入库，无需自备 OpenAPI 应用。 | MIT |
| [夸克网盘](plugins/quark-drive) | 把夸克网盘接入 Meridian：浏览、分享转存、识别整理、生成 STRM 和播放，用法与 115 一致。 | MIT |
| [OSM 共享池](plugins/osm-shared-pool) | 连接 OSM / ETKvNext 共享池按 TMDb 查找资源，支持 115 分享转存与 115 秒传双通道入库，可每日自动同步额度。 | MIT |


## 在 Meridian 里使用

官方仓库是内置的。打开 **插件中心 → 插件仓库** 就能看到这里的插件，点「安装」并确认权限即可。插件装好后默认停用，打开开关、填好设置再使用。

要添加第三方仓库，在同一个窗口里填写 `owner/repo` 或 GitHub 地址。Meridian 会读取该仓库默认分支上的 `index.json`；如果要指定分支，可以填 `https://github.com/owner/repo/tree/<分支>`。直接填写任意 `index.json` 的 http(s) 地址也可以。

第三方插件没有经过官方审核。安装前请确认你信任它的作者，并留意确认框里列出的权限。

## 仓库结构

```
index.json            插件市场索引（由 CI 生成，不要手改）
market.toml           仓库名称与插件包下载地址
wit/                  插件接口定义，与 Meridian 保持一致
template/             插件模板
plugins/<name>/       各个插件：plugin.toml、src/、ui/schema.json、assets/
shared/               多个插件共用的代码，不单独发布
xtask/                构建与打包工具（cargo xtask）
docs/developing.md    插件开发指南
```

## 开发

需要 [rustup](https://rustup.rs)。工具链和 `wasm32-wasip2` 目标由 `rust-toolchain.toml` 自动安装。

```bash
cargo xtask build      # 编译所有插件
cargo xtask package    # 编译、打包到 dist/，并重写 index.json
cargo test --workspace # 单元测试（在本机原生运行）
```

如果你装了 [mise](https://mise.jdx.dev)，也可以用 `mise run build|package|check`。

完整说明见 [插件开发指南](docs/developing.md)。

## 授权

每个插件单独授权，以插件目录里的 `LICENSE` 和 `plugin.toml` 的 `license` 为准。

- 仓库本身、`wit/`、`template/`、`shared/` 和 `xtask/`：MIT 或 Apache-2.0，二选一，见 [LICENSE-MIT](LICENSE-MIT)、[LICENSE-APACHE](LICENSE-APACHE)；
- `plugins/media-cover`：GPL-3.0-only。它的风格设计移植自 [wio-ki/MoviePilot-Plugins](https://github.com/wio-ki/MoviePilot-Plugins)，详见该目录的 `NOTICE`。随插件分发的字体使用 SIL Open Font License 1.1，见 `assets/fonts/README.md`。

插件在 Meridian 的 WebAssembly 沙箱里作为独立组件运行，通过公开的 WIT 接口与 Meridian 通信，不与 Meridian 的代码链接。
