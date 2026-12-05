# 动态封面

用片库里的海报和剧照，为 Meridian 的每个媒体库生成封面。

- **风格**：序幕（竖条画廊）、404（镂空大字）、对开（海报加取色面板），也可以每次运行轮换；
- **格式**：动态 GIF（384×216，12 秒循环）或静态 JPEG（1280×720）；
- **写入位置**：封面保存在 Meridian 里，Emby / Jellyfin 客户端连 Meridian 时就能看到。也可以同步到一台独立的 Emby / Jellyfin 服务器，按媒体库名称对应。

## 设置

| 项目 | 说明 |
| --- | --- |
| 风格 | 轮换，或固定一种 |
| 格式 | 动态 GIF 或静态 JPEG |
| 媒体库 | 要生成封面的媒体库名称，用逗号分隔；留空表示全部 |
| 标题 | 自定义标题，格式为 `媒体库=主标题\|副标题`，多条用分号分隔，例如 `电影=院线热映\|MOVIES；剧集=追剧`。未设置时，主标题用媒体库名称，副标题按类型显示 MOVIES / TV SHOWS / ANIME / COLLECTION |
| 自动更新 | 关闭、每隔几小时、每天或每周的固定时间，默认每天 04:00，按服务器时区计算 |
| 同步到媒体服务器 | 选择 Emby 或 Jellyfin 后，填写地址和 API 密钥 |

点「立即生成」会马上生成一次。插件打开后，按「自动更新」的设置定时重新生成。

没有海报和剧照的媒体库会被跳过。

## 授权

GPL-3.0-only。风格设计移植自 [wio-ki/MoviePilot-Plugins](https://github.com/wio-ki/MoviePilot-Plugins) 的 `mediacovergenerator`，详见 `NOTICE`。字体使用 SIL Open Font License 1.1，见 `assets/fonts/README.md`。
