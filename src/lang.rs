//! All text shown in the app. This is the only file with languages other than English.
//!
//! To add a language: add it to [`Lang`] and write one more [`Text`]. The compiler
//! points out anything that is missing. Words in {braces} are filled in at run time.

use crate::render::Prompts;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    #[default]
    English,
    TraditionalChinese,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::English, Lang::TraditionalChinese];

    /// Each language is listed under its own name.
    pub fn name(self) -> &'static str {
        match self {
            Lang::English => "English",
            Lang::TraditionalChinese => "繁體中文",
        }
    }

    pub fn text(self) -> &'static Text {
        match self {
            Lang::English => &ENGLISH,
            Lang::TraditionalChinese => &TRADITIONAL_CHINESE,
        }
    }
}

pub struct Text {
    pub language: &'static str,
    pub untitled: &'static str,

    // First screen
    pub welcome: &'static str,
    pub welcome_hint: &'static str,
    pub choose_file: &'static str,
    pub start_new: &'static str,
    /// In the order of [`crate::blank::DESIGNS`].
    pub design_names: [&'static str; 6],
    pub recent: &'static str,
    pub drop_to_open: &'static str,
    pub reading: &'static str,

    // Top bar
    pub file: &'static str,
    pub new: &'static str,
    pub open: &'static str,
    pub save: &'static str,
    pub save_as: &'static str,
    pub export: &'static str,
    pub undo: &'static str,
    pub redo: &'static str,
    pub add_text: &'static str,
    pub add_picture: &'static str,
    pub add_shape: &'static str,
    pub add_table: &'static str,
    pub table_size: &'static str,
    pub present: &'static str,
    /// In the order of [`crate::stage::SHAPES`].
    pub shape_names: [&'static str; 24],
    pub line_names: [&'static str; 3],

    // List of slides
    pub new_slide: &'static str,
    pub new_slide_as: &'static str,
    pub duplicate: &'static str,
    pub delete: &'static str,
    pub hide_slide: &'static str,
    pub show_slide: &'static str,
    pub is_hidden: &'static str,
    pub no_slides: &'static str,
    layouts: [&'static str; 6],

    // Slide
    pub prompts: Prompts,
    pub notes: &'static str,
    pub notes_hint: &'static str,
    pub larger: &'static str,
    pub smaller: &'static str,
    pub zoom_fit: &'static str,
    pub cut: &'static str,
    pub copy: &'static str,
    pub paste: &'static str,
    pub select_all: &'static str,

    // Panel: slide
    pub slide: &'static str,
    pub slide_hint: &'static str,
    pub layout: &'static str,
    pub background: &'static str,
    pub as_designed: &'static str,

    // Panel: text
    pub text: &'static str,
    pub font: &'static str,
    pub size: &'static str,
    pub bold: &'static str,
    pub italic: &'static str,
    pub underline: &'static str,
    pub strike: &'static str,
    pub text_color: &'static str,
    pub highlight: &'static str,
    pub align_left: &'static str,
    pub align_center: &'static str,
    pub align_right: &'static str,
    pub align_both: &'static str,
    pub at_top: &'static str,
    pub at_middle: &'static str,
    pub at_bottom: &'static str,
    pub bullets: &'static str,
    pub numbers: &'static str,
    pub level_up: &'static str,
    pub level_down: &'static str,
    pub line_spacing: &'static str,
    pub copy_look: &'static str,
    pub copy_look_hint: &'static str,
    pub link: &'static str,
    pub address_hint: &'static str,
    pub apply: &'static str,
    pub remove_link: &'static str,
    pub open_link_hint: &'static str,

    // Panel: colors
    pub no_color: &'static str,
    pub design_colors: &'static str,
    pub other_colors: &'static str,

    // Panel: shape
    pub shape: &'static str,
    pub line: &'static str,
    pub fill: &'static str,
    pub outline: &'static str,
    pub width: &'static str,
    pub dash_names: [&'static str; 3],
    pub arrow_start: &'static str,
    pub arrow_end: &'static str,

    // Panel: picture
    pub picture: &'static str,
    pub replace: &'static str,
    pub crop: &'static str,
    /// Left, top, right and bottom.
    pub sides: [&'static str; 4],
    pub whole_picture: &'static str,
    pub description: &'static str,
    pub description_hint: &'static str,

    // Panel: table
    pub table: &'static str,
    pub cell_hint: &'static str,
    pub row: &'static str,
    pub column: &'static str,
    pub add_before: &'static str,
    pub add_after: &'static str,
    pub cell_color: &'static str,

    // Panel: place
    pub several: &'static str,
    pub place: &'static str,
    pub from_left: &'static str,
    pub from_top: &'static str,
    pub place_width: &'static str,
    pub place_height: &'static str,
    pub angle: &'static str,
    pub order: &'static str,
    pub to_front: &'static str,
    pub forward: &'static str,
    pub backward: &'static str,
    pub to_back: &'static str,
    pub group: &'static str,
    pub ungroup: &'static str,

    // Panel: things that cannot be changed
    pub chart: &'static str,
    pub chart_note: &'static str,
    pub media: &'static str,
    pub play: &'static str,
    pub media_note: &'static str,
    pub media_missing: &'static str,
    pub unknown: &'static str,
    pub unknown_note: &'static str,

    // Presenting
    pub show_end: &'static str,

    // Export
    pub export_title: &'static str,
    /// In the order of [`crate::export::Format::ALL`].
    pub format_names: [&'static str; 3],
    pub hidden_left_out: &'static str,
    pub choose_place: &'static str,
    pub exporting: &'static str,
    pub export_done: &'static str,
    pub export_failed: &'static str,
    pub open_result: &'static str,
    pub open_folder: &'static str,

    // Dialogs
    pub cancel: &'static str,
    pub close: &'static str,
    pub back: &'static str,
    pub unsaved_title: &'static str,
    pub unsaved_body: &'static str,
    pub dont_save: &'static str,

    // Messages
    pub saved: &'static str,
    pub cannot_save: &'static str,
    pub cannot_open: &'static str,
    pub is_locked: &'static str,
    pub is_unknown: &'static str,
    pub is_keynote: &'static str,
    pub is_converted: &'static str,
    pub missing_fonts: &'static str,
    pub not_a_picture: &'static str,

    // File dialogs
    pub presentations: &'static str,
    pub pictures: &'static str,
}

/// What QuickSlides calls the layouts of new files, which is also what PowerPoint calls them.
const LAYOUTS: [&str; 6] =
    ["Title Slide", "Title and Content", "Two Content", "Section Header", "Title Only", "Blank"];

impl Text {
    /// Files have their own names for layouts. Only the usual ones can be translated.
    pub fn layout_name(&self, name: &str) -> String {
        match LAYOUTS.iter().position(|known| *known == name) {
            Some(index) => self.layouts[index].to_owned(),
            None => name.to_owned(),
        }
    }
}

static ENGLISH: Text = Text {
    language: "Language",
    untitled: "Untitled",

    welcome: "Open a presentation",
    welcome_hint: "PowerPoint (.pptx, .ppt) or OpenDocument (.odp). You can also drop a file here.",
    choose_file: "Choose a file",
    start_new: "Or start a new one",
    design_names: ["White", "Slate", "Harbor", "Orchard", "Brick", "Midnight"],
    recent: "Opened recently",
    drop_to_open: "Let go to open",
    reading: "Opening…",

    file: "File",
    new: "New",
    open: "Open…",
    save: "Save",
    save_as: "Save as…",
    export: "Export",
    undo: "Undo",
    redo: "Redo",
    add_text: "Text",
    add_picture: "Picture",
    add_shape: "Shape",
    add_table: "Table",
    table_size: "{columns} columns, {rows} rows",
    present: "Present",
    shape_names: [
        "Rectangle", "Rounded rectangle", "Ellipse", "Triangle", "Diamond", "Parallelogram",
        "Trapezoid", "Hexagon", "Cross", "Star", "Heart", "Cloud",
        "Arrow right", "Arrow left", "Arrow up", "Arrow down", "Arrow both ways", "Chevron",
        "Pointed box", "Speech bubble", "Round speech bubble", "Cylinder", "Ring", "Lightning bolt",
    ],
    line_names: ["Line", "Arrow", "Double arrow"],

    new_slide: "New slide",
    new_slide_as: "New slide with another layout",
    duplicate: "Duplicate",
    delete: "Delete",
    hide_slide: "Hide when presenting",
    show_slide: "Show when presenting",
    is_hidden: "Hidden when presenting",
    no_slides: "There are no slides yet.",
    layouts: LAYOUTS,

    prompts: Prompts {
        title: "Click to add a title",
        text: "Click to add text",
        picture: "Click to add a picture",
    },
    notes: "Notes",
    notes_hint: "What you want to say. The audience does not see this.",
    larger: "Larger",
    smaller: "Smaller",
    zoom_fit: "Whole slide",
    cut: "Cut",
    copy: "Copy",
    paste: "Paste",
    select_all: "Select all",

    slide: "Slide",
    slide_hint: "Click something on the slide to change it.",
    layout: "Layout",
    background: "Background",
    as_designed: "As designed",

    text: "Text",
    font: "Font",
    size: "Size",
    bold: "Bold",
    italic: "Italic",
    underline: "Underline",
    strike: "Strikethrough",
    text_color: "Text color",
    highlight: "Highlight",
    align_left: "Align left",
    align_center: "Center",
    align_right: "Align right",
    align_both: "Justify",
    at_top: "Text at the top",
    at_middle: "Text in the middle",
    at_bottom: "Text at the bottom",
    bullets: "Bullets",
    numbers: "Numbers",
    level_up: "One level up",
    level_down: "One level down",
    line_spacing: "Line spacing",
    copy_look: "Copy the look",
    copy_look_hint: "Copy the look of this text. Then drag across other text, or click it once for all of it.\nOr use Ctrl+Shift+C and Ctrl+Shift+V.",
    link: "Link",
    address_hint: "Web or mail address",
    apply: "Apply",
    remove_link: "Remove link",
    open_link_hint: "Ctrl+click opens it",

    no_color: "None",
    design_colors: "Colors of this design",
    other_colors: "Any other color",

    shape: "Shape",
    line: "Line",
    fill: "Fill",
    outline: "Outline",
    width: "Width",
    dash_names: ["Solid", "Dashes", "Dots"],
    arrow_start: "Arrow at the start",
    arrow_end: "Arrow at the end",

    picture: "Picture",
    replace: "Replace…",
    crop: "Crop",
    sides: ["Left", "Top", "Right", "Bottom"],
    whole_picture: "Show all of it",
    description: "Description",
    description_hint: "For people who cannot see the picture",

    table: "Table",
    cell_hint: "Click a cell to change its row and column.",
    row: "Row",
    column: "Column",
    add_before: "Add one before",
    add_after: "Add one after",
    cell_color: "Cell color",

    several: "{count} things selected",
    place: "Size and place",
    from_left: "From left",
    from_top: "From top",
    place_width: "Width",
    place_height: "Height",
    angle: "Angle",
    order: "Order",
    to_front: "To the front",
    forward: "Forward",
    backward: "Backward",
    to_back: "To the back",
    group: "Group",
    ungroup: "Ungroup",

    chart: "Chart",
    chart_note: "Charts can be moved and resized. Their numbers can only be changed in PowerPoint.",
    media: "Video or sound",
    play: "Play",
    media_note: "A double-click plays it as well. While presenting, one click is enough.",
    media_missing: "It cannot be played, as it is not in the file itself.",
    unknown: "Something else",
    unknown_note: "QuickSlides cannot show or change this. It stays in the file as it is.",

    show_end: "The end. Click or press Esc to go back.",

    export_title: "Export as",
    format_names: ["PDF document", "Pictures (PNG)", "Pictures (JPG), smaller files"],
    hidden_left_out: "Hidden slides are left out.",
    choose_place: "Choose a place…",
    exporting: "Exporting…",
    export_done: "Exported",
    export_failed: "The export did not work",
    open_result: "Open",
    open_folder: "Show in folder",

    cancel: "Cancel",
    close: "Close",
    back: "Back",
    unsaved_title: "Save your changes?",
    unsaved_body: "“{name}” has changes that are not saved yet.",
    dont_save: "Don't save",

    saved: "Saved",
    cannot_save: "Could not save the file: {error}",
    cannot_open: "“{name}” could not be opened: {error}",
    is_locked: "“{name}” is protected with a password. Remove the password in PowerPoint first.",
    is_unknown: "“{name}” is not a presentation that QuickSlides can read.",
    is_keynote: "Keynote files cannot be opened. In Keynote, choose File > Export To > PowerPoint first.",
    is_converted: "This file has an older or different format. Saving makes a new .pptx file, and the original stays as it is.",
    missing_fonts: "Not on this computer: {fonts}. Similar fonts are shown instead, so lines may break differently.",
    not_a_picture: "“{name}” is not a picture that QuickSlides can read.",

    presentations: "Presentations",
    pictures: "Pictures",
};

static TRADITIONAL_CHINESE: Text = Text {
    language: "語言",
    untitled: "未命名",

    welcome: "開啟簡報",
    welcome_hint: "PowerPoint（.pptx、.ppt）或 OpenDocument（.odp）。也可以直接把檔案拖進來。",
    choose_file: "選擇檔案",
    start_new: "或是建立新的簡報",
    design_names: ["純白", "石板", "海港", "果園", "紅磚", "午夜"],
    recent: "最近開啟",
    drop_to_open: "放開就會開啟",
    reading: "開啟中…",

    file: "檔案",
    new: "新增",
    open: "開啟…",
    save: "儲存",
    save_as: "另存新檔…",
    export: "匯出",
    undo: "復原",
    redo: "重做",
    add_text: "文字",
    add_picture: "圖片",
    add_shape: "圖案",
    add_table: "表格",
    table_size: "{columns} 欄 × {rows} 列",
    present: "播放",
    shape_names: [
        "矩形", "圓角矩形", "橢圓", "三角形", "菱形", "平行四邊形",
        "梯形", "六邊形", "十字", "星形", "愛心", "雲朵",
        "向右箭號", "向左箭號", "向上箭號", "向下箭號", "雙向箭號", "V 形箭號",
        "五邊形箭號", "對話框", "圓形對話框", "圓柱", "圓環", "閃電",
    ],
    line_names: ["直線", "箭頭", "雙向箭頭"],

    new_slide: "新增投影片",
    new_slide_as: "以其他版面配置新增",
    duplicate: "製作複本",
    delete: "刪除",
    hide_slide: "播放時隱藏",
    show_slide: "播放時顯示",
    is_hidden: "播放時會跳過",
    no_slides: "還沒有投影片。",
    layouts: ["標題投影片", "標題及內容", "兩個內容", "章節標題", "只有標題", "空白"],

    prompts: Prompts {
        title: "按一下以新增標題",
        text: "按一下以新增文字",
        picture: "按一下以新增圖片",
    },
    notes: "備忘稿",
    notes_hint: "寫下你要說的話，觀眾不會看到。",
    larger: "放大",
    smaller: "縮小",
    zoom_fit: "整張投影片",
    cut: "剪下",
    copy: "複製",
    paste: "貼上",
    select_all: "全選",

    slide: "投影片",
    slide_hint: "點選投影片上的東西就能修改。",
    layout: "版面配置",
    background: "背景",
    as_designed: "依照設計",

    text: "文字",
    font: "字型",
    size: "大小",
    bold: "粗體",
    italic: "斜體",
    underline: "底線",
    strike: "刪除線",
    text_color: "文字顏色",
    highlight: "螢光筆",
    align_left: "靠左對齊",
    align_center: "置中",
    align_right: "靠右對齊",
    align_both: "左右對齊",
    at_top: "文字靠上",
    at_middle: "文字置中",
    at_bottom: "文字靠下",
    bullets: "項目符號",
    numbers: "編號",
    level_up: "往上一層",
    level_down: "往下一層",
    line_spacing: "行距",
    copy_look: "複製格式",
    copy_look_hint: "複製這段文字的格式，再拖曳選取其他文字來套用，或點一下套用整段文字。\n也可以用 Ctrl+Shift+C 和 Ctrl+Shift+V。",
    link: "連結",
    address_hint: "網址或電子郵件",
    apply: "套用",
    remove_link: "移除連結",
    open_link_hint: "按住 Ctrl 點一下即可開啟",

    no_color: "無",
    design_colors: "這個設計的顏色",
    other_colors: "其他顏色",

    shape: "圖案",
    line: "線條",
    fill: "填滿",
    outline: "外框",
    width: "粗細",
    dash_names: ["實線", "虛線", "點線"],
    arrow_start: "起點箭頭",
    arrow_end: "終點箭頭",

    picture: "圖片",
    replace: "更換…",
    crop: "裁切",
    sides: ["左", "上", "右", "下"],
    whole_picture: "顯示整張",
    description: "說明文字",
    description_hint: "給看不到圖片的人",

    table: "表格",
    cell_hint: "點一下儲存格，就能修改它的列與欄。",
    row: "列",
    column: "欄",
    add_before: "在前面加一個",
    add_after: "在後面加一個",
    cell_color: "儲存格顏色",

    several: "已選取 {count} 個",
    place: "大小與位置",
    from_left: "左邊距離",
    from_top: "上方距離",
    place_width: "寬",
    place_height: "高",
    angle: "角度",
    order: "前後順序",
    to_front: "移到最前面",
    forward: "往前一層",
    backward: "往後一層",
    to_back: "移到最後面",
    group: "組成群組",
    ungroup: "取消群組",

    chart: "圖表",
    chart_note: "圖表可以移動和縮放，數字則要用 PowerPoint 修改。",
    media: "影片或聲音",
    play: "播放",
    media_note: "按兩下也可以播放。播放簡報時，按一下就好。",
    media_missing: "影片或聲音不在這個檔案裡，所以無法播放。",
    unknown: "其他內容",
    unknown_note: "QuickSlides 無法顯示或修改這個內容，它會原封不動留在檔案裡。",

    show_end: "播放結束。按一下或按 Esc 返回。",

    export_title: "匯出成",
    format_names: ["PDF 文件", "圖片（PNG）", "圖片（JPG），檔案較小"],
    hidden_left_out: "隱藏的投影片不會匯出。",
    choose_place: "選擇位置…",
    exporting: "匯出中…",
    export_done: "匯出完成",
    export_failed: "匯出失敗",
    open_result: "開啟",
    open_folder: "顯示所在資料夾",

    cancel: "取消",
    close: "關閉",
    back: "返回",
    unsaved_title: "要儲存變更嗎？",
    unsaved_body: "「{name}」有還沒儲存的變更。",
    dont_save: "不儲存",

    saved: "已儲存",
    cannot_save: "無法儲存檔案：{error}",
    cannot_open: "無法開啟「{name}」：{error}",
    is_locked: "「{name}」有密碼保護。請先在 PowerPoint 移除密碼。",
    is_unknown: "「{name}」不是 QuickSlides 能讀取的簡報。",
    is_keynote: "無法開啟 Keynote 檔案。請先在 Keynote 選「檔案 > 輸出至 > PowerPoint」。",
    is_converted: "這個檔案是較舊或不同的格式。儲存時會另外產生新的 .pptx，原始檔案不會改變。",
    missing_fonts: "這台電腦沒有這些字型：{fonts}。目前以相近的字型顯示，換行位置可能不同。",
    not_a_picture: "「{name}」不是 QuickSlides 能讀取的圖片。",

    presentations: "簡報",
    pictures: "圖片",
};
