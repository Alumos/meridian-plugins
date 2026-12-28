# 插件开发指南

Meridian 插件是一个 WebAssembly 组件（`wasm32-wasip2`），在 Meridian 的 Wasmtime 沙箱里运行。插件只能通过 `wit/meridian-plugin.wit` 里声明的接口和外界打交道，而且只能用到 `plugin.toml` 里申请过、用户安装时确认过的权限。

本指南以 Rust 为例。理论上任何能产出 WASI 0.2 组件的语言都可以，但目前只有 Rust 经过验证。

## 从模板开始

```bash
cp -r template plugins/my-plugin
```

然后修改：

1. `plugins/my-plugin/Cargo.toml`：把 `name` 改成 `meridian-plugin-my-plugin`；
2. `plugins/my-plugin/src/lib.rs`：把 `path: "../wit"` 改成 `path: "../../wit"`；
3. `plugins/my-plugin/plugin.toml`：改 `id`、`name`、`description`、`author`、`license`、`homepage` 和权限；
4. `plugins/my-plugin/ui/schema.json`：设置页表单。

`cargo xtask build` 会编译 `plugins/` 下的每个插件，`cargo xtask package` 会把它们打包进 `dist/` 并重写 `index.json`。`template/` 只用来编译检查，不会被打包。

## plugin.toml

```toml
[plugin]
id = "com.example.hello"        # 反向域名，全局唯一，发布后不要改
name = "示例插件"
version = "0.1.0"               # semver；相同版本号不会被当作更新
api_version = "1.0"             # WIT 接口的主版本，目前是 1.0
runtime = "wasm"
entry = "plugin.wasm"           # 固定值，打包时由 xtask 生成
capabilities = ["task"]         # 插件导出了哪些接口，见下表
allow_clone = true              # 用户能否建多个实例（例如多个通知渠道）
min_meridian_version = "0.1.0"  # 低于这个版本的 Meridian 不允许安装
description = "一句话说明"
author = "Your Name"
license = "MIT OR Apache-2.0"   # SPDX 表达式
homepage = "https://github.com/you/your-plugins"
icon = "assets/icon.png"        # 可选，assets/ 里不超过 32 KB 的 svg、png 或 webp；网盘插件会用它标明资源在哪个网盘

[permissions]
http_domains = ["api.example.com"]  # 允许访问的固定域名
config_domains = ["server_url"]     # 设置项里用户填写的地址，运行时放行其域名
events = []
secrets = ["api_key"]               # 加密保存的密钥，由 secret_input 字段写入
library = []                        # "read"：读取媒体库与图片；"cover"：更换媒体库封面

[ui]
schema = "ui/schema.json"

[drive]                              # 只用于 cloud-drive 插件
share_hosts = ["pan.example.com"]    # 分享链接的域名，助手和 Telegram 机器人据此认出链接

[secret_labels]                      # 可选，插件自己存入的密钥在凭据库里显示的名称
access_token = "访问令牌"
```

插件不能访问没有声明的域名、密钥和媒体库，宿主会直接拒绝调用。权限会在安装确认框里逐条展示给用户，所以只申请真正需要的。

### capabilities 与 WIT world

`wit_bindgen::generate!` 选用的 world 决定插件导出什么，`capabilities` 要与之对应：

| world | capabilities | 用途 |
| --- | --- | --- |
| `task-plugin` / `task-ui-plugin` | `task` | 由设置里的 `schedule` 字段定时触发，或由「自动化」工作流里的「运行插件任务」节点触发 |
| `library-plugin` | `task` | 同上，并可读取媒体库、读取插件包内的资源文件 |
| `notifier-plugin` | `notifier` | 通知渠道 |
| `search-plugin` | `search` | 资源搜索 |
| `search-task-plugin` | `search`、`task` | 资源搜索，另有定时任务，例如每日签到 |
| `downloader-plugin` | `downloader` | 下载器 |
| `subtitle-danmaku-plugin` | `subtitle-danmaku` | 字幕与弹幕 |
| `browse-plugin` | `browse` | 发现页的榜单 |
| `cloud-drive-plugin` | `cloud-drive` | 把一个网盘接入 Meridian，复用它的入库、整理和播放流程 |
| `theme-plugin` | `theme` | 全局声明式外观主题（色板、毛玻璃与代理壁纸） |
| `media-badges-plugin` | `media-badges` | 媒体规格徽章（如 Nuvio 徽章包） |
| `subtitle-translate-plugin` | `subtitle-translate` | 把字幕台词翻译成简体中文 |

带 `-ui` 或导出 `ui-actions` 的 world，可以响应设置页上的按钮。

## 宿主接口

| 接口 | 作用 | 限制 |
| --- | --- | --- |
| `host-config` | 读取实例设置（JSON 对象） | 不含密钥 |
| `host-secrets` | 读写声明过的密钥 | 只能按名字读取，无法枚举 |
| `host-http` | 发 HTTP 请求 | 只能访问 `http_domains` 和 `config_domains` 放行的域名；单次超时最多 15 秒 |
| `host-kv` | 每个实例独立的键值存储 | 键 ≤256 字节，值 ≤64 KiB |
| `host-log` | 写日志 | 每次调用最多 64 条，每条最多 1024 字 |
| `host-library` | 列出媒体库与作品、读取海报剧照、更换媒体库封面 | 需要 `library` 权限；每次最多列 100 部作品；`read-image` 返回 JPEG，宽度 16–1920，每次调用最多读 240 张；封面 ≤24 MiB，只能是 JPEG / PNG / GIF / WebP |
| `host-assets` | 读取插件包 `assets/` 里的文件 | 单个 ≤32 MiB，每次调用合计 ≤128 MiB |

每次调用都有资源预算。默认预算为 5000 万 fuel、64 MiB 内存、16 个 HTTP 请求和 30 秒。声明了 `library` 权限的插件放宽到 6000 亿 fuel、512 MiB 内存、64 个请求和 10 分钟，足够做图像处理。网盘插件为 20 亿 fuel、128 MiB 内存、48 个请求和 1 分钟。资源搜索和 `resolve` 为 2.5 亿 fuel（Meridian 0.7.14 起，更早的版本是默认预算），其余同默认预算。

解析 JSON 是最常见的 fuel 开销：把整份返回读成 `serde_json::Value`，每 KB 约花 10 万 fuel，几百 KB 就会用完默认预算。返回可能很大时，用只含所需字段的结构体来解析。

## 榜单（`browse`）

`list-categories` 返回 JSON 数组，每项是一个榜单：

| 字段 | 含义 |
| --- | --- |
| `id` | 只能用字母、数字和 `_-.`，最长 80 |
| `name` | 榜单名称 |
| `group` | 所属平台。插件覆盖多个平台时填写，发现页按它分组（Meridian 0.7.19 起） |
| `description` | 排名依据，显示在平台名称下面；同一平台取第一个榜单的 |

`fetch-category` 的 `items-json` 有两种写法：

- 作品数组。每项至少有 `title`，建议给出 `media_kind`（`movie`、`tv`、`anime`）、`release_year` 和 `rank`。Meridian 按片名和年份找到 TMDb 条目，再换成 TMDb 的名称、海报、简介和评分；找不到时才显示插件给的 `poster_url`、`overview` 和 `external_url`。拿不准年份就不要写，写错会对不上。
- `{"tmdb": {…}}`，由 Meridian 用用户自己的密钥查询 TMDb 热度（Meridian 0.7.19 起）。字段有 `kind`（必填）、`networks`（播出平台在 TMDb 的编号）、`genre`、`without_genres`、`aired_within_days`（只看最近多少天内有新集的剧集）和 `page`。

同一部剧的几季如果对到同一个 TMDb 条目，会合并成一条。

参考 [流媒体榜单](../plugins/streaming-charts)，两种都用到了。

## 资源搜索（`search`）

`search-resources` 每次收到一个关键词。Meridian 会先后用作品的原名和中文名各搜一次再合并，按 TMDb 编号列出资源、不给链接的站点只搜一次。`magnet-or-url` 是磁力链或 115 分享链接时直接使用，否则在用户取用时调用 `resolve` 动作换成链接。

`extra-json` 是 JSON 对象，常用字段：

| 字段 | 含义 |
| --- | --- |
| `info_hash` | 40 位十六进制哈希，用来去重 |
| `seeders` | 做种数。站点不统计时不要写：自动下载会跳过做种数为 0 的资源 |
| `published` | 发布时间，RFC 3339，或 RSS 里的 RFC 2822 日期。用来按时间排序 |
| `unlock_points` / `unlocked` | 解锁所需积分 / 是否已解锁 |

公开 BT 站可以直接用 `shared/bt-search`，参考 [Nyaa](../plugins/nyaa-search)：只需要写怎样读出资源列表。

## 设置页（ui/schema.json）

设置页由 Meridian 按 schema 渲染，插件不提供任何前端代码。

```json
{
  "schema_version": "1.0",
  "sections": [
    {
      "title": "连接",
      "fields": [
        { "type": "select", "key": "mode", "label": "模式", "default": "a",
          "options": [{ "value": "a", "label": "A" }, { "value": "b", "label": "B" }] },
        { "type": "text_input", "key": "server_url", "label": "地址", "placeholder": "http://..." },
        { "type": "secret_input", "key": "api_key", "label": "API 密钥", "vault_secret": "api_key",
          "visible_when": { "key": "mode", "in": ["b"] } },
        { "type": "number_input", "key": "limit", "label": "数量", "default": 10 },
        { "type": "toggle", "key": "enabled_x", "label": "开关", "default": true },
        { "type": "schedule", "key": "schedule", "label": "定时运行", "default": { "mode": "daily", "at": "04:00" } }
      ],
      "actions": [{ "id": "test", "label": "测试连接", "style": "primary" }]
    }
  ]
}
```

- `secret_input` 的值写入加密凭据库，插件通过 `host-secrets` 读取，`vault_secret` 必须出现在 `permissions.secrets` 里；
- 分区可以带 `qr_login`：`{"start":"qr_start","poll":"qr_poll","label":"扫码登录"}`，设置页会显示扫码按钮。`start` 动作返回 JSON 文本 `{"qr":"二维码内容","ticket":"…"}`；之后每 2 秒带着 `{"ticket":"…"}` 调用一次 `poll`，它返回 `{"status":"waiting"}`、`{"status":"done","message":"已登录"}` 或 `{"status":"expired"}`，3 分钟内没有完成就算过期。登录得到的凭据由插件用 `host-secrets` 保存，不要放进返回值；
- 点击按钮会调用插件的 `handle-action(id, payload)`，返回的字符串直接显示在按钮下方。
- 分区可以带 `points_action`：插件窗口会多出「积分」标签，打开时调用这个动作。动作返回 JSON 文本 `{"account":"名字","balance":42,"error":null,"history":[{"at":1765843200,"title":"普通签到","points":8,"balance":42}],"url":"https://…"}`，`history` 从新到旧，`at` 是 Unix 秒，读不到余额时把原因放进 `error`。旧版 Meridian 会忽略它；
- `schedule` 字段让 Meridian 按用户设定的时间调用插件的 `run-scheduled("schedule")`，只对导出了 `task` 的插件有效，每个表单只认第一个。它的值是 `{"mode":"interval","minutes":360}`、`{"mode":"daily","at":"04:00"}`、`{"mode":"weekly","weekday":1,"at":"04:00"}` 或 `{"mode":"off"}`，间隔最短 5 分钟，时间按服务器时区计算。只有插件处于启用状态才会运行；保存设置后，倒计时重新开始。

## 资源文件

插件包里的 `assets/` 目录会原样分发，插件用 `host-assets` 的 `read-asset("fonts/x.otf")` 读取，适合放字体、模板和小模型。请确认这些文件允许再分发，并把来源和授权写在该目录的 README 里。

## 测试

把与宿主无关的逻辑（解析、渲染、计算）写成普通 Rust 模块，在本机用 `cargo test` 跑。只把调用宿主接口的部分放进 `#[cfg(target_arch = "wasm32")]` 里。`plugins/media-cover` 就是这样组织的：

- `src/settings.rs`、`src/render.rs` 等都在本机测试；
- `examples/preview.rs` 可以用本地图片直接渲染出封面，方便查看效果。

要在 Meridian 里联调，先打包并开一个静态服务：

```bash
cargo xtask package --base-url http://127.0.0.1:8092/dist
python3 -m http.server 8092 --bind 127.0.0.1
```

然后在 Meridian 的「插件中心 → 插件仓库」里添加 `http://127.0.0.1:8092/index.json`。

## 插件包与索引

`cargo xtask package` 为每个插件生成 `<id>-<version>.tar.gz`，内容如下：

```
plugin.toml
plugin.wasm
ui/schema.json
assets/**
LICENSE* / NOTICE* / README.md
```

打包结果是可复现的：文件排序固定，时间戳归零。安装时 Meridian 会校验 `index.json` 里的 SHA-256，校验不一致就拒绝安装。插件包下载最大 64 MiB，解压后最多 2000 个文件、256 MiB。

`index.json`（schema 1）的格式：

```json
{
  "schema": 1,
  "name": "仓库名",
  "plugins": [
    {
      "id": "com.example.hello", "name": "示例插件", "version": "0.1.0",
      "description": "…", "author": "…", "license": "MIT", "homepage": "…",
      "api_version": "1.0", "min_meridian_version": "0.1.0",
      "capabilities": ["task"], "permissions": { "http_domains": [], "…": [] },
      "package_url": "https://…/com.example.hello-0.1.0.tar.gz",
      "sha256": "…", "size": 12345
    }
  ]
}
```

## 发布自己的插件仓库

1. Fork 本仓库，删掉 `plugins/` 下不需要的插件；
2. 把 `market.toml` 改成你自己的仓库名和下载地址（`https://github.com/<you>/<repo>/releases/download/packages`）；
3. 推送到 `main`。`.github/workflows/release.yml` 会编译、测试、打包，把插件包上传到名为 `packages` 的 Release，再把新的 `index.json` 提交回 `main`；
4. 在 Meridian 里添加 `<you>/<repo>`。

要发布新版本，提高 `plugin.toml` 里的 `version` 再推送即可。已安装旧版本的用户会在插件仓库里看到「更新」按钮，更新时实例和设置都会保留。

## 接口版本

`wit/meridian-plugin.wit` 与 Meridian 内置的那份保持一致。1.x 版本只做向后兼容的增加，旧插件不需要重新编译。如果插件用到了较新的接口，请把 `min_meridian_version` 设为首个提供这些接口的 Meridian 版本。

## 全局外观主题（`theme`）

[二次元全局主题](../plugins/anime-theme/README.md) 是一个最小的 Rust/WASM 参考。清单声明 `capabilities = ["theme"]`，并使用 `theme-plugin` world 实现 `resolve-theme`。输出声明式 JSON：全局及明暗色板、宿主内置按钮风格、玻璃参数、可选 HTTPS 壁纸。宿主只接受已知外观变量和受限值，不执行插件提供的 CSS 或脚本。

壁纸由宿主经同源接口代理，初始 URL 和重定向目标必须在批准域名内；失败时不影响基础主题。启用时生效，关闭时宿主移除所有插件外观参数。最低宿主版本为 `0.1.9`。

## 字幕翻译（`subtitle-translate`）

[AI 字幕翻译](../plugins/subtitle-translate/README.md) 是官方参考实现。清单声明 `capabilities = ["subtitle-translate"]`，并使用 `subtitle-translate-plugin` world 实现 `translate-lines`。

宿主负责读取字幕文件、判断哪些视频缺少简体中文、拆分批次、保留时间轴和 ASS 样式、保存结果；插件只把一批台词变成简体中文。每次调用收到 `subtitle-lines`：`source-language`（`zh-Hant`、`en`、`ja`、`ko`，未知时为 `und`）、`context-json`（片名、年份、季集等）、`preceding`（上文，仅供参考）和 `lines`。必须按原顺序返回同样条数的译文，条数不对时宿主会重试。

这类调用的时限是 2 分钟，单次 HTTP 请求最长 90 秒，最多 4 次请求。错误里 `retryable` 为真时（例如限流、服务端错误），宿主会退避后重试。最低宿主版本为 `0.1.22`。

## 媒体规格徽章（`media-badges`）

[Nuvio 媒体徽章](../plugins/nuvio-badges/README.md) 是官方参考实现。清单声明 `capabilities = ["media-badges"]`，并使用 `media-badges-plugin` world 实现 `resolve-badges`。输出声明式 JSON（包含尺寸、是否仅显示已探测文件、各展示位开关以及规范键映射的图标 URL / 降级配色），宿主完成同源图片代理与磁盘缓存，与全局外观主题互补共存。最低宿主版本为 `0.1.19`。

## 网盘（`cloud-drive`）

[夸克网盘](../plugins/quark-drive/README.md) 是官方参考实现。清单声明 `capabilities = ["cloud-drive"]`，并使用 `cloud-drive-plugin` world 实现 `cloud-drive` 接口：账号信息、列目录、新建、移动、重命名、删除、取下载地址、查看分享和转存分享。识别、命名、STRM、字幕和播放都由宿主负责，插件只和网盘打交道。

- 每个启用的实例在 Meridian 里是一个存储账号。ID 是任意字符串，根目录固定为 `"0"`；同一个文件在移动、改名后 ID 应保持不变；
- `create-folder` 遇到同名目录时返回已有目录的 ID；`move-entries` 和 `save-share` 要等网盘真正完成后再返回；`delete-entries` 应把文件放进回收站；
- `resolve-link` 返回的 `headers` 不为空时，视频由 Meridian 带着这些请求头转发，地址的域名必须在 `http_domains` 内；为空时播放器直接跳转到该地址；
- `playback-link` 可以另给一个播放器能直接打开的地址（不能带请求头，可以是网盘转码过的版本），播放时优先使用；没有就返回 `none`，出错时宿主也会改用 `resolve-link`。读取媒体信息、字幕和服务端转码始终用 `resolve-link` 的原文件；
- 错误码 `AUTH_EXPIRED` 表示需要重新登录，`RATE_LIMITED` 表示暂停请求，`NOT_FOUND` 表示文件不存在。`message` 会原样显示给管理员，请写成看得懂的话，不要带上 Cookie 等凭据；
- 卸载时宿主会清掉这个账号的全部记录和生成的文件，不会调用插件去删除网盘里的内容。

最低宿主版本为 `0.7.0`。
