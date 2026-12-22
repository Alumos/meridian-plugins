# 数据说明

- `ptskm.jpg`：OSM 原作者官方微信收款码（原样逐字节保留自上游 `ETKvNext/frontend/public/img/ptskm.jpg`，SHA-256 `f7cce612582327df6cadd5455081a1a13f7edee15cbb9d5cc975a22182ba8498`），仅用于在插件「获取授权」分页内展示官方 Plus / Pro 授权购买与共享池贡献点充值渠道。所有费用均直接归属 OSM 原作者，本插件不经手任何资金。放在 `data/` 下由 `build.rs` 在编译期预编码为 Base64 Data URL，避免在插件包内与 `plugin.wasm` 重复存放两份原图。
