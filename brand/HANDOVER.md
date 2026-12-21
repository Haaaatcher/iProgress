# iProgress — 交付说明（Handover）

## 1. 设计决策

- **方向**：第一轮三个概念（Rising i / ip Ligature / Floating Cards）中选定 **A · Rising i**。小写 `i` 与进度条合为一个图形：圆点是滑块，竖笔是填充槽。
- **容器**：深色圆角卡片直接来自 `iprogress-viewer` 的悬浮卡片（Ink `#12161F`、圆角 52/224 ≈ 23%），让图标在桌面上与产品界面同源。
- **配色**：沿用 viewer 现有强调色 Sky `#38BDF8` 作为圆点；新增 Slate `#3B4A66`（未填充槽）与 Mist `#F1F5FA`（填充）两个 Ink 家族明度层，保持 2 个品牌色 + 2 个中性层。
- **字标**：自绘圆角几何单线体 `iprogress`（笔画 22、x-height 104、圆字外径 108），笔画粗细与图标竖笔（50/224）呼应；字标 `i` 的圆点复用 Sky，与图标圆点成对。全部为填充路径，无字体依赖。
- **连续轮廓**：大字标此前由圆环、胶囊、弧带叠合，放大后 `p` 的碗与竖笔、`r` 的肩部、`g` 的尾钩、`e` 的横笔等交接处出现缺口/凸点；现全部重绘为单一连续闭合路径（无叠合笔画）：`p` 采用平顶肩部并将字碗右移 4，使字怀与竖笔留出 4 的实心连接；`r` 改为平顶圆端肩部，内侧曲线与竖笔相切；`g` 的碗、右竖笔与尾钩连成一条外轮廓，字怀改为 60 × 64 椭圆以避开竖笔；`e` 横笔右端与外圆齐平、右下角为单一圆端；`s` 两段相切弧合成单一路径。
- **单色策略**：彩色图标依赖三层明度，直接单色化会变成实心方块，因此另做**裸 `i` 单色母版**（圆点 + 环形槽 + 平顶填充，单路径 nonzero 合并），用于黑/白/单色、反白与单色组合。
- **小尺寸**：`iprogress-symbol-small.svg` 满版 256（rx 56），圆点/竖笔加粗（r 27 / 宽 60），填充 66%，槽色略提亮（`#44546F`），供 favicon、app icon、PWA 图标使用。

## 2. 几何规格（256 网格）

| 元素 | 主图标 | 小尺寸版 |
|---|---|---|
| 卡片 | 224 × 224，r 52，x/y 16 | 满版 256，r 56 |
| 圆点 | r 23 @ (128, 70) | r 27 @ (128, 66) |
| 进度槽 | 50 × 100，r 25 @ (103, 106) | 60 × 106，r 30 @ (98, 106) |
| 填充 | 60%（y 146–206），顶部圆角 r 4 | 66%（y 142–212），顶部圆角 r 4 |

- **单色 `i` 符号**：圆点 r 34 @ (128, 48)；外槽 80 × 144 r 40 @ (88, 100)；内孔 44 × 108 r 22 @ (106, 118)；填充 60%（可见 y 161–226，底部延伸入槽底以消除接缝）。
- **字标**：基线 192，x-height 88–192（圆字溢至 86–194），圆字外径 108（内径 64），降部 240，笔画 22，圆点 r 13.5 @ y 68；字距（i-p-r-o-g-r-e-s-s）26 / 18 / 14 / 20 / 18 / 14 / 18 / 18；各字母均为单一连续闭合轮廓（`p` 宽 112、`r` 宽 65、`g`/`e`/`o` 宽 108、`s` 宽 65）。
- **横向组合**：图标缩放 0.84（卡片高 188），字标缩放 0.95，间距 46，画布 1095 × 256。
- **堆叠组合**：画布 869 × 455；图标 0.84，字标 0.95，间距 34。
- **字标单独文件**：887 × 206（四边留白 10）。

## 3. 测试结果

- `svg_audit.py`：`iprogress-symbol.svg`、`-symbol-small.svg`、`-wordmark.svg`、`-wordmark-mono.svg`、`-horizontal.svg`、`-horizontal-mono.svg`、`-stacked.svg`、`-stacked-mono.svg` 均为 **100/100，无问题**；`-symbol-mono.svg` 99/100（仅 INFO：细长比例 0.43:1，符合字母 `i` 本身形态）。
- **大字标连续性**：横向 / 堆叠 / 字标 / 深底 / 单色在 1600 px 与 4× 局部放大下逐一检查；`p`、`r`、`g`、`e`、`s` 接合处均为连续闭合轮廓（相切过渡或干净的凹角），无缺口、凸点、咬合或叠合接缝。
- **16 / 24 / 32 / 64 px**：小尺寸图标在 16 px 仍可读出圆点 + 竖笔 + 填充（见展示板第 3 页与 `brand/exports/web/favicon-16.png`）。
- **单色 / 反白**：黑色、白色、Sky、Ink 单色版已逐一渲染检查；白底黑版、Ink 底白版与 Ink 底 Sky 版对比清晰；已修复单色 `i` 中填充与环槽的接缝（改为单路径 nonzero）。
- **深底**：`iprogress-horizontal-dark.svg` 在 `#0D1117` / `#12161F` 上卡片边界呈轻微层次，字标 Mist 清晰。
- **对比度**：Mist/Ink 16.5 : 1；Sky/Ink 8.45 : 1；Sky/白 2.14 : 1（因此 Sky 不用于白底字标）；Slate/Ink 1.74 : 1（有意低对比，作为未填充槽）。
- **展示板**：`brand/board/presentation.html` + 5 张 slide PNG（README、app icon、网站、终端、贴纸、社交头像）。

## 4. 文件清单

```text
brand/
  masters/                   9 个矢量母版（彩色 5 + 单色几何 4）
  exports/svg/               17 个单色/反白/单色变体 SVG
  exports/png/               22 个变体 PNG + 8 个彩色母版 PNG
  exports/web/               favicon.ico / favicon.svg / PNG 图标 / app icon / maskable / manifest / head-snippet
  board/                     spec.json、presentation.html、slides/slide-01..05.png
  GUIDELINES.md              使用指南
  HANDOVER.md                本文件
  build_logo.py              母版生成脚本
  concepts/                  第一轮概念稿与概念总览图
  iterations/                过程稿与检查渲染

crates/iprogress-viewer/assets/   icon-128.png / icon-128.rgba（窗口图标）
```

## 5. 未完成 / 待办

- **商标检索**：未做任何商标或近似图形排查；公开使用前请做专业检索与反向图片检索。本交付不构成法律意见。
- **Pantone 校色**：CMYK 为公式换算；Sky `#38BDF8` 超出普通 CMYK 色域，Pantone 2985 C / Black 6 C / 7546 C 均为近似，印刷前请核对实物色卡。
- **轮廓**：字标与单色 `i` 均为连续闭合轮廓（无同色叠合笔画），可直接用于常规印刷、刻字与刺绣；若工艺要求单一合并复合路径，在矢量软件中对字母执行 Outline / Unite 即可。
- **印刷母版**：本环境只提供 SVG 与 PNG；PDF / EPS / AI 母版请由矢量软件从 SVG 导出（彩色母版为 RGB，印刷请按 CMYK/专色转换）。
- **字体授权**：字标为自绘路径，无第三方字体；指南建议的界面字体为系统自带字体（Segoe UI / Consolas 等），不随交付分发。

## 6. 接入记录（文档与程序）

- **文档**：`README.md`、`docs/MVP-TECHNICAL-DESIGN.md`、`sdk/typescript/README.md`、`sdk/python/README.md`、`skills/iprogress/README.md` 顶部加入 `<picture>` 标志（自动适配 GitHub 浅色 / 深色主题），`README.md` 文档列表新增品牌指南链接。
- **程序（viewer）**：
  - `crates/iprogress-viewer/src/main.rs` 标题栏左侧状态圆点替换为品牌 `i` 标记（`draw_brand_mark`，按 `brand/masters/iprogress-symbol.svg` 几何用 egui 绘制），状态由右侧 pill 表达。
  - 窗口图标：`ViewportBuilder::with_icon` 使用 `crates/iprogress-viewer/assets/icon-128.rgba`（由 `brand/masters/iprogress-symbol-small.svg` 渲染为 128×128 RGBA；同目录保留 `icon-128.png` 作为来源参考）。
- **Skill 打包**：`scripts/package-skill.ps1` 会把 `brand/masters/iprogress-horizontal{,-dark}.svg` 复制进 Skill 产物的 `brand/masters/`，保证打包后的 SDK / Skill README 标志链接有效；已重新打包并安装到 OpenCode（`npx skills add .\skills\iprogress --skill iprogress -a opencode -y`）。
- **验证**：`.\scripts\acceptance.ps1` 与 `.\scripts\acceptance.ps1 -IncludeViewer` 均通过（含真实窗口启动、lease 接管/恢复与关闭验收）；viewer 实际启动截图确认标题栏标记显示正常。

## 7. 重新生成

```powershell
python brand\build_logo.py          # 重新生成 brand/masters/*.svg
```

导出变体使用 logo-design skill 的 `export_variants.py`（参数见 `brand/board/spec.json` 与本文档第 4 节）；展示板：

```powershell
python <skill>\scripts\presentation_board.py brand\board\spec.json -o brand\board\presentation.html --png-dir brand\board\slides
```
