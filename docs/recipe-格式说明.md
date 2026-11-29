# 出片流程包（recipe）格式说明 · v1

一个 **recipe** 是一套"从某个来源到视频"的流程：从哪里读、读什么、填哪个模板、哪些直接填、哪些让
Claude 写、出哪些语言。它由 AI 按[生成提示词](recipe-生成提示词.md)生成，导入 Vimmer 后，首页
"从…生成"里就多一个入口：点开，输入网址或选数据文件，按这套流程做出视频（每种语言一个项目）。

recipe 只是数据（JSON 和模板文件），不含程序。Vimmer 有一个通用引擎来执行它，所以导入时能先做
格式检查；引擎改进了，所有 recipe 都跟着受益。现在写死在代码里的"商品页 → 商品视频"就是第一个
recipe（见文末例 1）。

## 1. 文件夹结构

```
<recipe-id>/
  recipe.json          必须：本说明的格式
  template/            可选：自带的模板（template.json、timeline.json、assets/），格式同 templates/
  samples/             必须：样例输入，至少一个（保存下来的网页 .html、数据 .csv/.xlsx/.json）
  icon.png             可选：入口按钮的图标
```

导入后放在应用数据文件夹的 `recipes/<id>/`；命令行也可直接用文件夹路径。

## 2. recipe.json 总览

```jsonc
{
  "schema": "vimmer-recipe/1",
  "id": "ur-rental",                     // 字母、数字、-；导入后的文件夹名
  "name": "UR 租房物件视频",
  "description": "从 UR 都市机构的物件页生成竖屏租房视频：外观、房租、户型、设备、交通。",
  "button": "从 UR 物件页生成",           // 首页入口上的字
  "input":     { ... },                  // 3. 输入：接受什么
  "read":      { ... },                  // 4. 读取：取出哪些字段和图片
  "template":  { ... },                  // 5. 模板
  "fill":      { ... },                  // 6. 填写：直接填 / Claude 写 / 图片 / 可选部分
  "languages": { ... },                  // 7. 语言
  "video":     { ... },                  // 8. 视频名、项目名
  "samples":   [ ... ]                   // 9. 样例和预期结果（检查用）
}
```

## 3. input：接受什么

```jsonc
"input": {
  "kind": "url",                         // url | table | json
  "prompt": "粘贴 UR 物件页的地址",       // 输入框上方的说明
  "placeholder": "https://www.ur-net.go.jp/chintai/kanto/tokyo/…html",
  "url_patterns": ["https://www.ur-net.go.jp/chintai/*"],   // 只接受这些地址（* 为任意）；省略：任何 http(s)

  // 可选：列表页 → 多个视频。地址符合 list_patterns 时，先读列表，取出每个条目的链接，逐个出片。
  "list": {
    "list_patterns": ["https://www.ur-net.go.jp/chintai/kanto/tokyo/list/*"],
    "item_links": { "css": "a.item_link" },              // 条目链接；或 {"pattern": "https://…/chintai/*/[0-9]+_[0-9]+.html"}
    "max": 50
  }
}
```

`kind: "table"`：CSV 或 Excel，一行一个视频（或 `"one_video_per": "file"`：整个文件一个视频）。

```jsonc
"input": {
  "kind": "table",
  "prompt": "选择从学生管理系统导出的名单（CSV 或 Excel）",
  "formats": ["csv", "xlsx"],
  "sheet": "名单",                       // Excel：哪个工作表；省略：第一个
  "header_row": 1,
  "one_video_per": "row",                // row | file
  "pick_rows": true,                     // 弹窗里先列出各行，勾选要做的（学生只做自己那行）
  "files_relative_to": "table"           // 表格里的照片路径相对于表格所在文件夹
}
```

`kind: "json"`：系统 API 或导出的 JSON；`"items": "$.students[*]"` 指出条目所在位置，一个条目
一个视频。

## 4. read：取出哪些字段和图片

### 4.1 网页读取（`kind: url`）

```jsonc
"read": {
  "fetch": {
    "via": "auto",                       // auto（curl，被拒时改用 Chrome）| browser | curl
    "wait_css": ".room_info",            // 用 Chrome 时：等这个元素出现再读（动态页面）
    "pictures": {
      "min_side": 500,
      "max": 60,
      "skip_alt": ["logo", "icon", "バナー"],      // alt 或文件名含这些词的图片不要
      "skip_url": ["/common/", "/banner/"],
      "only_in_css": "#main"                       // 只要这个区域里的图片；省略：全页
    },
    "clips": 0
  },
  "fields": [ ... ]                      // 4.3
}
```

读取结果和商品导入一样：网页文字（每张图片的位置标成 `[P07]`）、图片编号 P01… 及其文件、
大小、alt、所在位置，再加上下面按规则取出的**字段**。

### 4.2 数据读取（`kind: table` / `json`）

字段直接来自列（`from: "column"`）或 JSON 路径（`from: "json"`）。照片列给文件路径，引擎会
把照片作为图片 P01… 加入。

### 4.3 字段（fields）

每个字段一个 id，取值规则写在 `from` 里。引擎依次试 `from` 列出的规则，第一个取到值的为准
（`from` 可以是一条规则或一个数组）。

| from | 写法 | 取什么 |
|---|---|---|
| `table` | `{"table": ["家賃", "賃料"]}` | 页面上"标题→值"的表格（`<th><td>`、`<dt><dd>`、两列的行）中，标题含这些词之一的值 |
| `css` | `{"css": "h1.room_name"}`，可加 `"attr": "content"` | 第一个匹配元素的文字（或属性）。完整的 CSS 选择器 |
| `css_all` | `{"css_all": "ul.equipment li"}` | 所有匹配元素的文字，成为列表 |
| `jsonld` | `{"jsonld": "offers.price"}` | 页面 schema.org JSON-LD 里的路径 |
| `meta` | `{"meta": "og:title"}` | `<meta>` 标签的值 |
| `product` | `{"product": "price"}` | 商店的商品数据（Shopify 的 `/products/<handle>.js`，或页面的 schema.org Product）：`name`、`vendor`、`kind`、`price`、`currency`、`description`、`url` |
| `pattern` | `{"pattern": "徒歩(\\d+)分", "group": 1}` | 在网页文字里用正则取值（`"all": true` 取全部，成为列表） |
| `column` | `{"column": ["姓名", "名前", "Name"]}` | 表格输入：列名为这些之一的值 |
| `json` | `{"json": "$.profile.hobbies"}` | JSON 输入：路径 |
| `value` | `{"value": "UR都市機構"}` | 固定值 |
| `claude` | `{"claude": "最近的车站名和步行分钟数"}` | 规则取不到时，交给 Claude 从材料里找（与写作同一次调用，见 6.2） |

字段的其他设置：

```jsonc
{
  "id": "rent",
  "label": "房租",                        // 给人看的名字（检查、出错信息、发给 Claude 的材料）
  "from": [{"table": ["家賃"]}, {"pattern": "家賃\\s*([\\d,]+)円"}],
  "type": "money",                       // text | number | money | area | date | list | file | url
  "required": true,                      // 取不到就停下并说明（不会花钱）
  "clean": ["trim", "no_spaces"],        // trim | no_spaces | first_line | digits | halfwidth
  "split": "、"                          // type list：把一个值按这个分隔符分成列表
}
```

类型的作用：`number`/`money` 取出数字（"85,000円" → 85000），`area` 取面积数字（"45.2㎡"
→ 45.2），`date` 统一成 YYYY-MM-DD，`list` 为多个值，`file` 为本地文件（照片列）。

## 5. template：用哪个模板

```jsonc
"template": { "id": "property-listing" }     // Vimmer 自带的模板
"template": { "path": "template" }           // recipe 自带的模板（文件夹里的 template/）
```

自带模板的格式与 `templates/<id>/` 完全相同（template.json、timeline.json、assets/、可选的
groups 和 `limits: "full-width"`）。能用已有模板就用已有的。

## 6. fill：怎么填

模板的每个位置（slot）最终由下面某一种方式填写，优先级从上到下：

1. `direct`：由字段直接算出，不经 Claude（事实、数字、名称）。
2. `pictures`：图片位置按规则取图，不经 Claude。
3. `claude`：交给 Claude 写（文字）或选（图片编号）。
4. 都没有：可选的位置留空，必须的位置用模板的示例值（检查时会警告）。

### 6.1 direct：字段 → 位置

```jsonc
"direct": {
  "name": "{{building}}",
  "rent": "{{rent}}",                               // 数字位置：取数字
  "fee": "共益費 {{fee|money}}円",
  "fact_label_1": "間取り",  "fact_1": "{{layout}}",
  "fact_label_2": "面積",    "fact_2": "{{size|number:1}}㎡",
  "address": "{{address}}",
  "access_1": "{{access[0]}}",  "access_2": "{{access[1]}}",  "access_3": "{{access[2]}}",
  "feature_*": "{{equipment[*]}}",                  // 列表铺到一组位置：feature_1…feature_8
  "shop": "UR都市機構",
  "accent_color": "#0a7c4a"
}
```

- `{{字段}}`、`{{列表[0]}}`；`*` 把列表依次铺到同名编号的位置上，多出的丢弃，不够的留空
  （`*` 位置配一个不是列表的表达式时，每个编号位置都填同一个值）。
- 格式：`|money`（千分位）、`|number:1`（小数位）、`|date:YYYY年M月`、`|upper`、
  `|default:文字`、`|max:14`（超长时在词或标点处截断）。
- 字段取不到时这个位置当作没有值：可选的位置留空，属于可选部分（group）的整项去掉；
  必须的位置用模板的示例值，并在结果里说明（批量出片不接受空的必须位置）。
- 图片规则把某项的图片留空时（没有那么多图），这一项的文字也不交给 Claude，整项去掉。

### 6.2 claude：交给 Claude 的部分

```jsonc
"claude": {
  "slots": "rest",                       // rest：direct/pictures 没填的位置都交给 Claude；或列出位置 id
  "see_pictures": true,                  // 给 Claude 看图片的小图（320px），选图更准，稍贵
  "material": ["fields", "page_text", "pictures"],   // 发给 Claude 的材料：字段表、网页文字（带图片标记）、图片清单
  "guidance": "竖屏租房视频，日语。只用材料里的事实，房租、面积、楼层等数字不要改写。卖点写成短句，体言止め。",
  "picture_rules": "户型图（間取り図）放 floor_plan；photo_1 放建筑外观；photo_2… 放室内、厨房、浴室、阳台、周边，不要地图、标志、横幅。",
  "model": "claude-sonnet-5-5",
  "parts": 50                            // 每次调用最多多少个位置（大模板分几次写，可选部分不拆开）
}
```

Claude 写的部分沿用现有机制：图片位置以编号（P07）出现，分几次调用时后面的调用知道前面写了
什么，超出字数的会被退回重写一次，写之前先显示费用。

### 6.3 pictures：图片按规则取

```jsonc
"pictures": {
  "photo_1":    { "alt": ["外観"], "else": "first" },       // alt 含"外観"的第一张，没有就用第一张
  "floor_plan": { "alt": ["間取"], "url": ["madori"] },     // alt 或地址含这些词
  "photo_*":    { "rest": true, "max": 8 }                  // 其余图片依次铺开
}
```

表格输入的照片：`"photo": {"field": "photo"}`（字段 type 为 file）。规则取不到的图片位置，
在 `claude.slots` 为 `rest` 时交给 Claude 选。

### 6.4 groups：可选部分

```jsonc
"groups": {
  "feature": { "count": "{{equipment|count}}" },  // 由数据决定几项
  "plan":    { "count": 1, "if": "floor_plan" },  // 有户型图才出现（if：一个字段或位置）
  "point":   "claude"                             // 由 Claude 决定写几项
}
```

省略的组：由填进去的内容决定（与 `vimmer template batch` 相同：有内容的项保留，空的去掉）。

### 6.5 checks：出片前的检查（可选）

```jsonc
"checks": [
  { "slot": "rent", "equals": "{{rent}}" },               // Claude 不得改动的数字
  { "slot": "narration_intro", "mentions": ["{{building}}"] },
  { "slot": "*", "not_contains": ["※要確認", "TODO"] }
]
```

不通过时：结果里列出，项目照样做出来，方便改。

## 7. languages：语言

```jsonc
"languages": {
  "standard": "ja",                      // 标准语言；"source"：按来源的语言判断
  "offer": ["zh", "en"],                 // 弹窗里可勾选的其他语言：由标准版翻译，图片、数字和部分不变
  "keep": ["name", "address", "phone"]   // 翻译时原样保留的位置（专有名词、地址、电话）
}
```

## 8. video：名字

```jsonc
"video": {
  "name": "{{building}} {{room}}",       // 项目名；各语言再加 "(English)" 等
  "orientation": "template"              // 用模板的方向
}
```

## 9. samples：样例与预期

```jsonc
"samples": [
  {
    "input": "samples/ur-room-1.html",                    // 保存下来的网页（或 .csv/.xlsx/.json）
    "url": "https://www.ur-net.go.jp/chintai/kanto/tokyo/20_1234.html",   // 网页样例的原地址
    "expect": {
      "fields": { "rent": 85000, "layout": "2DK", "size": 45.2 },
      "slots": { "rent": 85000, "fact_1": "2DK" },
      "pictures": { "floor_plan": "madori" }               // 图片位置 → 应选中的图片地址（或文件名）的一部分
    }
  }
]
```

`vimmer recipe check` 用样例检查：每个必须的字段都能取到，`expect` 里的值一致，`direct` 引用的
字段和位置都存在，填出来的值不超出模板的字数限制。只读取样例和做估价，不调用 Claude。

## 10. 命令和应用

| 做什么 | 命令行 | 应用 |
|---|---|---|
| 检查 | `vimmer recipe check <dir>` | 导入时自动检查，有问题不导入并列出 |
| 试读样例 | `vimmer recipe try <dir> --sample 1 --estimate`：字段、图片、哪些位置谁来填、费用 | — |
| 出片 | `vimmer recipe run <dir或id> <网址或文件> [--also en,zh] [--yes]` | 首页"从…生成" → 选 recipe → 输入 → 读取 → 显示费用 → 确认 → 每种语言一个项目 |
| 导入 | `vimmer recipe import <dir>` | "导入流程…"，选文件夹或 .zip |
| 列出 | `vimmer recipe list` | "从…生成"的列表 |

## 例 1：商品页（现在的商品视频改写成 recipe）

```jsonc
{
  "schema": "vimmer-recipe/1",
  "id": "product-page",
  "name": "商品页视频",
  "button": "从商品页生成",
  "input": { "kind": "url", "prompt": "粘贴商品页的地址" },
  "read": {
    "fetch": { "via": "auto", "pictures": { "min_side": 500, "max": 60 }, "clips": 3 },
    "fields": [
      { "id": "name",  "from": [{ "product": "name" }, { "jsonld": "name" }, { "meta": "og:title" }] },
      { "id": "price", "from": [{ "product": "price" }, { "jsonld": "offers.price" }], "type": "money" },
      { "id": "brand", "from": [{ "product": "vendor" }, { "jsonld": "brand.name" }] }
    ]
  },
  "template": { "id": "product-showcase" },
  "fill": {
    "direct": { "price": "{{price}}" },
    "claude": { "slots": "rest", "see_pictures": true, "material": ["fields", "page_text", "pictures"] }
  },
  "languages": { "standard": "source", "offer": ["zh", "ja", "en"] },
  "video": { "name": "{{name}}" },
  "samples": [{ "input": "samples/dryer.html", "url": "https://kinujo.jp/zh/pages/products_dryer_premium" }]
}
```

（完整的文件在 `recipes/product-page/`。）

## 例 2：学生介绍（表格）

```jsonc
{
  "schema": "vimmer-recipe/1",
  "id": "student-intro",
  "name": "学生介绍视频",
  "button": "从学生名单生成",
  "input": { "kind": "table", "prompt": "选择导出的学生名单", "formats": ["csv", "xlsx"], "one_video_per": "row", "pick_rows": true },
  "read": {
    "fields": [
      { "id": "name",   "from": { "column": ["姓名", "名前", "Name"] }, "required": true },
      { "id": "class",  "from": { "column": ["班级", "クラス", "Class"] } },
      { "id": "photo",  "from": { "column": ["照片", "写真", "Photo"] }, "type": "file" },
      { "id": "hobbies","from": { "column": ["爱好", "趣味"] }, "type": "list", "split": "、" },
      { "id": "awards", "from": { "column": ["获奖", "受賞"] }, "type": "list", "split": "；" },
      { "id": "words",  "from": { "column": ["自我介绍", "一言"] } }
    ]
  },
  "template": { "path": "template" },
  "fill": {
    "direct": { "name": "{{name}}", "class": "{{class}}", "hobby_*": "{{hobbies[*]}}", "award_*": "{{awards[*]}}", "quote": "{{words}}" },
    "pictures": { "portrait": { "field": "photo" } },
    "claude": { "slots": ["narration_intro", "narration_end"], "guidance": "用学生的口吻，两三句，亲切自然，只用表格里的内容。" }
  },
  "languages": { "standard": "zh", "offer": ["en", "ja"], "keep": ["name"] },
  "video": { "name": "{{class}} {{name}}" },
  "samples": [{ "input": "samples/class-3-2.csv", "expect": { "fields": { "name": "王小明" } } }]
}
```

`claude.slots` 只列了两段旁白：其余全由表格直接填，不需要 Claude 也能出片（这时费用为 0，弹窗
不再询问费用）。

## 已定

- 列表页一次出很多个视频时：先读完所有条目，再合计显示一次费用，确认一次。
- CSS 选择器：完整支持（标签、class、id、属性、后代、子元素、`:nth-of-type` 等）。
- 需要登录才能看的网页：不支持，用导出文件（table/json）。

## 已实现（引擎和命令行）

- 引擎：`vimmer_storyboard::recipe`（格式和检查）、`recipe_read`（读取和字段规则）、
  `recipe_fill`（表达式、图片规则、可选部分、交给 Claude 的部分、结果行）、`recipe_run`
  （费用、调用 Claude、翻译、样例试读）。
- 命令：`vimmer recipe check | try | run | list | import`。
- 自带的 recipe：`recipes/product-page/`。示例：`rust-core/crates/vimmer-storyboard/testdata/recipes/`
  里的 `rental-sample`（租房网页）和 `student-sample`（学生名单 CSV）。
- 应用里的入口：首页"Make from…"列出所有 recipe（自带的和用"Import a recipe…"导入的），选一个后输入网址或选文件 → 读取 → 选条目、语言、模型 → 显示费用并确认 → 每个视频每种语言一个项目（`desktop/src-tauri/src/recipes.rs`、`studio/RecipeDialog.tsx`）。
