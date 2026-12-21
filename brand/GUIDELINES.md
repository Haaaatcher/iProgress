# iProgress — Logo 使用指南（精简版）

## 1. 标志

- **概念**：小写 `i` 的圆点是进度滑块，竖笔是随进度上升的填充槽；深色圆角卡片对应 viewer 的悬浮进度窗。
- **版本**：横向组合 · 堆叠组合 · 图标（含 16 px 小尺寸版）· 字标 · 单色 / 反白
- **文字名称**：正文与产品名写作 **iProgress**；标志中的字标固定为定制小写 **iprogress**（已转曲，不依赖字体）。

| 用途 | 文件 |
|---|---|
| 主图标（彩色） | `brand/masters/iprogress-symbol.svg` |
| 小尺寸图标（favicon / app icon 母版） | `brand/masters/iprogress-symbol-small.svg` |
| 单色 `i` 符号母版 | `brand/masters/iprogress-symbol-mono.svg` |
| 横向组合（浅底） | `brand/masters/iprogress-horizontal.svg` |
| 横向组合（深底） | `brand/masters/iprogress-horizontal-dark.svg` |
| 堆叠组合 | `brand/masters/iprogress-stacked.svg` |
| 字标 | `brand/masters/iprogress-wordmark.svg` |
| 单色 / 反白组合与字标 | `brand/exports/svg/iprogress-{symbol-mono,wordmark,horizontal,stacked}-{black,white,mono-38bdf8,mono-12161f}.svg` |
| 网页图标全套 | `brand/exports/web/`（`favicon.ico`、`favicon.svg`、`favicon-16/32/48.png`、`apple-touch-icon.png`、`icon-192/512.png`、`maskable-512.png`、`site.webmanifest`、`head-snippet.html`） |
| PNG 位图 | `brand/exports/png/` |
| 展示板 | `brand/board/presentation.html` 与 `brand/board/slides/` |

## 2. 安全留白

四周留白 ≥ **1 × 圆点直径**（以标志中的圆点为 1 个单位）：

- 主图标 / 小尺寸图标：圆点直径 = 图标宽度的 **18%**（46 / 256）。
- 横向、堆叠组合与字标：以符号圆点直径为基准；字标 `i` 的圆点约为其 0.6 倍，取较大值（符号圆点直径）最稳妥。

任何文字、图形或版面边缘都不得进入该留白；留白随标志等比缩放。

## 3. 最小尺寸

| 版本 | 屏幕 | 印刷 |
|---|---|---|
| 横向组合 | 宽 ≥ 120 px | 宽 ≥ 32 mm |
| 堆叠组合 | 宽 ≥ 96 px | 宽 ≥ 26 mm |
| 主图标（深色卡片） | 24 px | 7 mm |
| 小尺寸图标 / favicon | 16 px（使用 `-small` 或 `exports/web/`） | 5 mm |
| 单色 `i` 符号 | 高 ≥ 20 px | 高 ≥ 6 mm |
| 字标 | 宽 ≥ 110 px | 宽 ≥ 30 mm |

## 4. 色彩

### 主色

| 名称 | HEX | RGB | CMYK | Pantone（近似） | 用途 |
|---|---|---|---|---|---|
| Ink | `#12161F` | 18 22 31 | 42 29 0 88 | Black 6 C | 图标卡片、字标、单色标志 |
| Sky | `#38BDF8` | 56 189 248 | 77 24 0 3 | 2985 C | 圆点、强调色（仅深底或大色块） |
| Slate | `#3B4A66` | 59 74 102 | 42 27 0 60 | 7546 C | 未填充的进度槽（小尺寸版用 `#44546F`） |
| Mist | `#F1F5FA` | 241 245 250 | 4 2 0 2 | 纸白 / 656 C | 进度填充、深底字标 |

> 品牌色只有 **Ink + Sky** 两色；Slate 与 Mist 是 Ink 家族的明度层级，用于把“已填充 / 未填充”区分开。
> CMYK 为换算参考值，Sky 属于 CMYK 色域外的鲜亮蓝，印刷前请以 Pantone 实物色卡校色。

### 批准的组合

- 彩色横向 / 堆叠 / 字标 / 主图标：白色或浅色底（`#FFFFFF`、`#F1F5FA`）
- 深色底（`#0D1117`、`#12161F`）：`iprogress-horizontal-dark.svg`（Mist 字标 + Sky 圆点），或单色白 / 单色 Sky 版本
- 单色黑：白底；单色 Ink：浅色底
- 照片或复杂背景：使用深色圆角卡片图标，或在平稳区域使用单色版本
- 不要把纯 Sky 字标或白色标志放在白底上（Sky 对白底对比度仅 2.1 : 1）

## 5. 字体

- **字标**：`iprogress` 为自绘圆角几何小写字母（全部为路径，每个字母为单一连续闭合轮廓），无需安装字体，**不要用现成字体重打或替换**。
- **界面与文档**：系统无衬线（`Segoe UI` / `system-ui`）；**代码**：等宽（`Cascadia Mono` / `Consolas` / `ui-monospace`）。不引入额外字体家族。

## 6. 禁用

不要拉伸或压扁 · 不要使用调色板以外的颜色 · 不要旋转 · 不要添加阴影、描边、渐变或特效 · 不要重新排列或缩放组合中的部件 · 不要在杂乱背景上直接放置（加卡片容器或改用单色版） · 不要用文字重新排出字标 · **不要把彩色主图标直接转成单色**（会变成实心方块，请使用 `-mono` 单色文件） · 不要在浅色底上使用白色版或纯 Sky 文字版。

## 7. 联系与主文件

- 母版：`brand/masters/` · 导出：`brand/exports/` · 展示板：`brand/board/presentation.html`
- 程序接入：viewer 标题栏标记与窗口图标见 `crates/iprogress-viewer/src/main.rs` 与 `crates/iprogress-viewer/assets/`
- 生成脚本：`brand/build_logo.py`（修改几何或字距后重新生成母版）
- 商标与授权问题请先做专业检索；本指南不构成法律意见。
