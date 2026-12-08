# AI 字幕翻译

为缺少简体中文字幕的片源补齐字幕，配合 Meridian 0.1.22 及以上版本使用。

在「媒体库预览」的作品菜单里点「补齐简中字幕」，Meridian 会逐集检查：已有简体中文（包括内封中文）的跳过；有繁体外挂字幕的在本地转换为简体，不调用模型；只有外文外挂字幕的交给你配置的大模型翻译。生成的字幕保存在 Meridian 里，影院和 Emby 客户端都能直接选用，不会写回网盘。

## 设置

- 接口地址：兼容 OpenAI Chat Completions 的地址，例如 `https://api.openai.com/v1`、`https://api.deepseek.com/v1`，也可以是自建服务；
- API Key：加密保存；
- 模型：翻译字幕不需要深度推理，选普通对话模型更快也更省；思考型模型可以把「思考强度」调到最低；
- 中外双语：每条字幕在译文下保留原文；
- 额外要求：会附加到翻译提示词里。

保存后点「试译一句」检查配置。

## 用量

一集 45 分钟的剧集约 1.5 万 token，一部 2 小时的电影约 4 万 token；重复的台词只翻一次。

## 授权

插件本身为 MIT。繁简转换使用 [ferrous-opencc](https://github.com/apoint123/ferrous-opencc)（Apache-2.0）及其内置的 [OpenCC](https://github.com/BYVoid/OpenCC) 词典（Apache-2.0）。
