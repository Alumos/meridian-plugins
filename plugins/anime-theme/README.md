# 二次元全局主题

安装需 Meridian **0.1.9 或更新版本**。在「插件仓库」安装后打开插件开关：网页工作台、登录页和内置影院使用日系配色、毛玻璃和按钮样式。关闭插件恢复浏览器原先选择的 Meridian 主题，无需重启。外部 Emby 客户端不受影响。

默认使用 [loliapi 随机 ACG 壁纸](https://www.loliapi.com/acg/)，可在设置里「换一张壁纸」、调低透明度，或关闭壁纸。壁纸由服务端读取，不会让每个浏览器直接请求第三方站点。图片不随插件分发；服务离线、重定向目标不在清单或图片无效时，仍保留主题配色。

## 给开发者

- [`plugin.toml`](plugin.toml)：声明 `theme` 能力、最低宿主版本和 HTTPS 壁纸域名。每一跳重定向都须通过宿主的域名与地址检查；自定义壁纸地址只额外批准其配置中的域名，不会自动批准跳转目标。
- [`ui/schema.json`](ui/schema.json)：设置表单和操作 ID，沿用其他 Rust 插件的声明式 UI。这里的字段名与下方的配置结构对应。
- [`src/theme.rs`](src/theme.rs)：接受配置 JSON，返回 `light_tokens`、`dark_tokens`、`button_style`、`glass` 和可选 `wallpaper`。只提供宿主认可的颜色、尺寸、阴影或渐变参数，不返回 CSS 规则、HTML 或 JavaScript。两套色板支持即时切换浅色和深色基底。
- [`src/lib.rs`](src/lib.rs)：`theme-plugin` WIT 胶水。`resolve-theme` 读取配置并输出样式参数，`refresh_wallpaper` 把刷新序号放进实例 KV，不需要保存媒体库信息或密钥。

完成新插件后先用 `cargo test -p meridian-plugin-anime-theme` 跑原生测试，再用 `cargo xtask package` 编译 WASM 并按标准发布流程打包。启用多个主题时，宿主只选一个，不会混合不同插件的参数。
