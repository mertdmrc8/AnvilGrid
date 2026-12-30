//! Uygulama durumu (`AppState`), seçim modeli, pano (Excel TSV) kopyala/yapıştır ve
//! arka plan dosya/güncelleme iletişim kanalları.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

/// Verilen dosya yolunun desteklenen bir görsel uzantısına sahip olup olmadığını döndürür.
pub fn is_supported_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let low = e.to_ascii_lowercase();
            AppState::SUPPORTED_IMAGE_EXTENSIONS.contains(&low.as_str())
        })
        .unwrap_or(false)
}

use anvilgrid_core::{
    col_index_to_letters, flash_fill_column, infer_fill_value_signed, parse_a1_ref, AHashSet,
    BorderLine,
    CellStyle, CellValue, ChartKind, ColorRgb, ColumnSummary, FindMatch, PivotAgg, SelectionStats,
    TablePreset, UniqueColumnValues, Workbook, WorkbookFindMatch,
};

use crate::context_menu::ContextMenuState;
use crate::fonts::SystemFontManager;
use crate::theme::{ExcelPalette, ThemeMode};
use crate::updater::{ReleaseInfo, UpdateEvent};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RibbonPopup {
    FontPicker(egui::Pos2),
    FontSizeMenu(egui::Pos2),
    FillColor(egui::Pos2),
    FontColor(egui::Pos2),
    BorderMenu(egui::Pos2),
    CellStyles(egui::Pos2),
    CondFormatMenu(egui::Pos2),
    RibbonOverflow(egui::Pos2),
    QuickFormulaMenu(egui::Pos2),
    UndoHistory(egui::Pos2),
    RedoHistory(egui::Pos2),
    QatCustomize(egui::Pos2),
}

/// İzleme Penceresi satırı — kullanıcı tarafından satır içi düzenlenebilir özel etiket taşır.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchEntry {
    pub sheet_idx: usize,
    pub row: u32,
    pub col: u32,
    pub label: String,
}

impl WatchEntry {
    pub fn new(sheet_idx: usize, row: u32, col: u32) -> Self {
        Self {
            sheet_idx,
            row,
            col,
            label: String::new(),
        }
    }
}

/// Hazır adlandırılmış hücre stili tanımı (`Giriş → Hücre Stilleri` galerisi için).
#[derive(Clone, Debug)]
pub struct NamedCellStylePreset {
    pub name: &'static str,
    pub style: CellStyle,
}

/// Canlı Etkileşimli Özet Tablo (Pivot Alan Listesi) yapılandırması.
#[derive(Clone, Debug)]
pub struct ActivePivotConfig {
    pub spec: anvilgrid_core::PivotSpec,
    pub target_sheet: usize,
    pub filter_col: Option<usize>,
    pub filter_value: Option<String>,
}

/// Özel Sayı Biçimi Oluşturucu penceresi durumu.
pub struct CustomNumFmtDialogState {
    pub open: bool,
    pub format_code: String,
}

impl Default for CustomNumFmtDialogState {
    fn default() -> Self {
        Self {
            open: false,
            format_code: "#,##0.00 \"₺\"".to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RibbonTab {
    File,
    Home,
    Insert,
    PageLayout,
    Formulas,
    Data,
    Review,
    View,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellCoord {
    /// Visual row index (0..visible_row_count).
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Selection {
    pub anchor: CellCoord,
    pub focus: CellCoord,
}

impl Default for Selection {
    fn default() -> Self {
        let origin = CellCoord { row: 0, col: 0 };
        Self {
            anchor: origin,
            focus: origin,
        }
    }
}

impl Selection {
    pub fn normalized(&self) -> (usize, usize, usize, usize) {
        (
            self.anchor.row.min(self.focus.row),
            self.anchor.row.max(self.focus.row),
            self.anchor.col.min(self.focus.col),
            self.anchor.col.max(self.focus.col),
        )
    }

    pub fn set_single(&mut self, row: usize, col: usize) {
        let c = CellCoord { row, col };
        self.anchor = c;
        self.focus = c;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConditionKind {
    None,
    Equals,
    NotEquals,
    Contains,
    NotContains,
    StartsWith,
    EndsWith,
    GreaterThan,
    GreaterOrEqual,
    LessThan,
    LessOrEqual,
    Between,
    AboveAverage,
    BelowAverage,
    IsBlank,
    IsNotBlank,
}

pub struct FilterPopupState {
    pub col: usize,
    pub anchor_pos: egui::Pos2,
    pub unique: UniqueColumnValues,
    pub search_query: String,
    pub add_to_existing: bool,
    pub selected_values: AHashSet<String>,
    pub include_blanks: bool,
    pub all_selected: bool,
    pub cond_kind: ConditionKind,
    pub cond_val1: String,
    pub cond_val2: String,
}

pub struct FindDialogState {
    pub open: bool,
    pub replace_mode: bool,
    pub find_text: String,
    pub replace_text: String,
    pub case_sensitive: bool,
    /// `false` = Etkin Sayfa, `true` = Tüm Çalışma Kitabı
    pub search_workbook: bool,
    pub matches: Vec<FindMatch>,
    pub detailed_matches: Vec<WorkbookFindMatch>,
    pub total_match_count: usize,
    pub current_match: usize,
    pub status: String,
}

impl Default for FindDialogState {
    fn default() -> Self {
        Self {
            open: false,
            replace_mode: false,
            find_text: String::new(),
            replace_text: String::new(),
            case_sensitive: false,
            search_workbook: false,
            matches: Vec::new(),
            detailed_matches: Vec::new(),
            total_match_count: 0,
            current_match: 0,
            status: String::new(),
        }
    }
}

/// 1.000.000 hücre kapasitesi aşıldığında gösterilen Büyük Kopyalama Uyarısı durumu.
#[derive(Clone, Debug)]
pub struct LargeCopyWarningState {
    pub total_cells: usize,
    pub rows: usize,
    pub cols: usize,
}

/// Muhasebe: Borç / Alacak ve Otomatik Yürüyen Bakiye penceresi durumu.
#[derive(Clone, Debug)]
pub struct DebitCreditDialogState {
    pub open: bool,
    pub debit_col: usize,
    pub credit_col: usize,
    pub balance_col: usize,
    pub start_row: usize,
    pub end_row: usize,
    pub opening_balance_str: String,
    pub add_grand_total: bool,
    pub error_msg: String,
}

impl Default for DebitCreditDialogState {
    fn default() -> Self {
        Self {
            open: false,
            debit_col: 1,
            credit_col: 2,
            balance_col: 3,
            start_row: 1,
            end_row: 10,
            opening_balance_str: "0".to_string(),
            add_grand_total: true,
            error_msg: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetDiffKind {
    OnlyInA,
    OnlyInB,
    ValueDiff,
}

impl SheetDiffKind {
    pub fn label_tr(self) -> &'static str {
        match self {
            SheetDiffKind::OnlyInA => "Yalnız A'da (Eksik)",
            SheetDiffKind::OnlyInB => "Yalnız B'de (Yeni)",
            SheetDiffKind::ValueDiff => "Farklı Değer",
        }
    }
}

#[derive(Clone, Debug)]
pub struct SheetDiffEntry {
    pub kind: SheetDiffKind,
    pub location: String,
    pub row_a: Option<usize>,
    pub row_b: Option<usize>,
    pub col_a: usize,
    pub col: usize,
    pub val_a: String,
    pub val_b: String,
    pub numeric_delta: Option<f64>,
}

/// İki Tablo / Sayfa Karşılaştırma penceresi durumu.
#[derive(Clone, Debug)]
pub struct CompareSheetsDialogState {
    pub open: bool,
    pub sheet_a: usize,
    pub sheet_b: usize,
    pub range_a: String,
    pub range_b: String,
    pub use_key_col: bool,
    pub key_col: usize,
    pub diffs: Vec<SheetDiffEntry>,
    pub only_a_count: usize,
    pub only_b_count: usize,
    pub changed_count: usize,
    pub ran: bool,
    pub status: String,
}

impl Default for CompareSheetsDialogState {
    fn default() -> Self {
        Self {
            open: false,
            sheet_a: 0,
            sheet_b: 0,
            range_a: String::new(),
            range_b: String::new(),
            use_key_col: false,
            key_col: 0,
            diffs: Vec::new(),
            only_a_count: 0,
            only_b_count: 0,
            changed_count: 0,
            ran: false,
            status: String::new(),
        }
    }
}

/// Formül Koruması aktifken bir formül hücresinin üzerine düz veri yazma / silme onay isteği.
#[derive(Clone, Debug)]
pub enum PendingFormulaOverwrite {
    EditCell {
        sheet_idx: usize,
        phys_row: usize,
        col: usize,
        existing_formula: String,
        new_text: String,
    },
    ClearSelection {
        sheet_idx: usize,
        formula_cells: Vec<(usize, usize, String)>,
    },
}

/// Metin Olarak Saklanan Sayıları Algıla & Topluca Dönüştür penceresi durumu.
#[derive(Clone, Debug)]
pub struct TextNumbersDialogState {
    pub open: bool,
    pub scope_selection_only: bool,
    /// `(phys_row, col, raw_text, parsed_f64)`
    pub candidates: Vec<(usize, usize, String, f64)>,
    pub status: String,
}

impl Default for TextNumbersDialogState {
    fn default() -> Self {
        Self {
            open: false,
            scope_selection_only: true,
            candidates: Vec::new(),
            status: String::new(),
        }
    }
}

/// Yapıştırma sonrası yüzen `(Ctrl) Yapıştır ▾` Akıllı Yapıştırma hapı bağlamı.
#[derive(Clone, Debug)]
pub struct LastPasteContext {
    pub sheet_idx: usize,
    pub start_vr: usize,
    pub start_c: usize,
    pub rows: usize,
    pub cols: usize,
    pub mode: PasteSpecialMode,
    pub transpose: bool,
    pub post_paste_rev: u64,
    pub prev_row_heights: Vec<(usize, Option<f32>)>,
    pub prev_col_widths: Vec<(usize, f32)>,
}

/// Arka plan hesaplama / sıralama işleminin canlı ilerleme ve iptal bağlamı.
pub struct ActiveBgProgress {
    pub title: String,
    pub progress_tenths: std::sync::Arc<std::sync::atomic::AtomicU32>,
    pub cancel_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub started_at: Instant,
}

/// KDV & Tevkifat hesaplama yönü.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VatCalcMode {
    /// Matrah (KDV Hariç) -> KDV + (Tevkifat) + KDV Dahil
    #[default]
    ExcludeToInclude,
    /// KDV Dahil -> KDV Hariç + KDV + (Tevkifat)
    IncludeToExclude,
}

/// Tek Tıkla KDV & Tevkifat Hesaplayıcı (Muhasebe Paketi) penceresi durumu.
#[derive(Clone, Debug)]
pub struct VatTevkifatDialogState {
    pub open: bool,
    pub source_col: usize,
    pub target_start_col: usize,
    pub start_row: usize,
    pub end_row: usize,
    pub mode: VatCalcMode,
    pub vat_rate_pct: u32,
    /// Tevkifat payı (`0` = Yok, `2` = 2/10, `3` = 3/10, `5` = 5/10, `7` = 7/10, `9` = 9/10).
    pub tevkifat_num: u32,
    pub add_grand_total: bool,
    pub error_msg: String,
}

impl Default for VatTevkifatDialogState {
    fn default() -> Self {
        Self {
            open: false,
            source_col: 0,
            target_start_col: 1,
            start_row: 1,
            end_row: 1,
            mode: VatCalcMode::ExcludeToInclude,
            vat_rate_pct: 20,
            tevkifat_num: 0,
            add_grand_total: true,
            error_msg: String::new(),
        }
    }
}

/// Özelleştirilebilir Hızlı Erişim Araç Çubuğu (QAT) komut kataloğu.
pub const QAT_CATALOG: &[(&str, &str)] = &[
    ("auto_sum", "Otomatik Toplam"),
    ("average", "Ortalama"),
    ("format_painter", "Biçim Boyacısı"),
    ("format_cells", "Hücreleri Biçimlendir"),
    ("sort_asc", "Sırala A→Z"),
    ("autofilter", "Otomatik Filtre"),
    ("formula_guard", "Formül Koruması"),
    ("compare_sheets", "Tablo Karşılaştır"),
    ("vat_tevkifat", "KDV & Tevkifat"),
    ("export_pdf", "PDF Dışa Aktar"),
    ("recalc_now", "Şimdi Hesapla (F9)"),
];

pub struct SortDialogState {
    pub open: bool,
    pub col: usize,
    pub ascending: bool,
    pub use_col2: bool,
    pub col2: usize,
    pub asc2: bool,
    pub use_col3: bool,
    pub col3: usize,
    pub asc3: bool,
    pub has_header: bool,
}

impl Default for SortDialogState {
    fn default() -> Self {
        Self {
            open: false,
            col: 0,
            ascending: true,
            use_col2: false,
            col2: 1,
            asc2: true,
            use_col3: false,
            col3: 2,
            asc3: true,
            has_header: true,
        }
    }
}

/// Kaydedilmemiş değişiklik uyarısından sonra çalıştırılacak bekleyen işlem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingDirtyAction {
    None,
    CloseApp,
    NewWorkbook,
    OpenFile,
    OpenPath(PathBuf),
}

pub struct CondFmtDialogState {
    pub open: bool,
    /// 0: >, 1: <, 2: Arasında, 3: Eşittir, 4: İçerir, 5: Yinelenenler, 6: Veri Çubuğu, 7: 3-Renkli Ölçek, 8: Formül
    pub kind_idx: usize,
    pub val1: String,
    pub val2: String,
    /// 0: Kırmızı Vurgu, 1: Yeşil Vurgu, 2: Sarı Vurgu, 3: Mavi Vurgu
    pub preset_idx: usize,
}

impl Default for CondFmtDialogState {
    fn default() -> Self {
        Self {
            open: false,
            kind_idx: 0,
            val1: "1000".to_string(),
            val2: "5000".to_string(),
            preset_idx: 0,
        }
    }
}

/// Koşullu Biçimlendirme Kural Yöneticisi penceresi durumu.
#[derive(Default)]
pub struct CfManagerDialogState {
    pub open: bool,
    pub editing_idx: Option<usize>,
    pub edit_range: String,
    pub edit_formula_or_val: String,
    pub edit_fill: Option<ColorRgb>,
    pub edit_text: Option<ColorRgb>,
}

/// Hızlı Formül Değerlendirme modalı durumu (`Formüller → Formülü Değerlendir`).
#[derive(Default)]
pub struct FormulaEvalDialogState {
    pub open: bool,
    pub sheet_idx: usize,
    pub row: usize,
    pub col: usize,
    pub step_index: usize,
    /// `false` = Hücre biçimi (örn. `937,73`), `true` = Tam hassasiyet (15–17 basamak, örn. `937.7249999999999`).
    pub full_precision: bool,
    pub trace: Option<anvilgrid_formula::FormulaEvalTrace>,
}

/// Senaryo Yöneticisi (`Veri → Senaryo Yöneticisi`) durumu.
pub struct ScenarioManagerDialogState {
    pub open: bool,
    pub selected_idx: Option<usize>,
    pub new_name: String,
    pub change_entries: Vec<(u32, u32, String)>,
    pub add_cell_ref: String,
    pub add_cell_val: String,
    pub result_cells_input: String,
    pub error_msg: String,
}

impl Default for ScenarioManagerDialogState {
    fn default() -> Self {
        Self {
            open: false,
            selected_idx: None,
            new_name: "Baz".to_string(),
            change_entries: Vec::new(),
            add_cell_ref: String::new(),
            add_cell_val: String::new(),
            result_cells_input: String::new(),
            error_msg: String::new(),
        }
    }
}

/// Veri Tablosu (1/2 Değişkenli Duyarlılık Matrisi) durumu (`Veri → Veri Tablosu`).
pub struct DataTableDialogState {
    pub open: bool,
    pub formula_cell: String,
    pub row_input_cell: String,
    pub row_values_text: String,
    pub use_two_var: bool,
    pub col_input_cell: String,
    pub col_values_text: String,
    pub output_start_cell: String,
    pub error_msg: String,
}

impl Default for DataTableDialogState {
    fn default() -> Self {
        Self {
            open: false,
            formula_cell: "B5".to_string(),
            row_input_cell: "B2".to_string(),
            row_values_text: "10, 20, 30, 40, 50".to_string(),
            use_two_var: false,
            col_input_cell: "B3".to_string(),
            col_values_text: "0.05, 0.10, 0.15".to_string(),
            output_start_cell: "D2".to_string(),
            error_msg: String::new(),
        }
    }
}

/// AnvilGrid → AnvilWrite Canlı Tablo Köprüsü JSON anlık görüntüsü.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct BridgeTableSnapshot {
    pub source_path: Option<String>,
    pub sheet_name: String,
    pub range_a1: String,
    pub rows: Vec<Vec<String>>,
    pub updated_at: String,
}

pub struct ValidationDialogState {
    pub open: bool,
    /// true = Liste (virgülle ayrılmış), false = Sayı Aralığı
    pub is_list: bool,
    pub list_text: String,
    pub min_str: String,
    pub max_str: String,
}

impl Default for ValidationDialogState {
    fn default() -> Self {
        Self {
            open: false,
            is_list: true,
            list_text: "Evet, Hayır, Beklemede".to_string(),
            min_str: "0".to_string(),
            max_str: "100000".to_string(),
        }
    }
}

pub struct CommentDialogState {
    pub open: bool,
    pub phys_row: usize,
    pub col: usize,
    pub text: String,
}

impl Default for CommentDialogState {
    fn default() -> Self {
        Self {
            open: false,
            phys_row: 0,
            col: 0,
            text: String::new(),
        }
    }
}

/// AnvilGrid "Hücreleri Biçimlendir..." (`Ctrl+1`) penceresi sekmeleri.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatCellsTab {
    Number,
    Alignment,
    Font,
    Border,
    Fill,
    Protection,
}

pub struct FormatCellsDialogState {
    pub open: bool,
    pub tab: FormatCellsTab,
    pub orig_style: CellStyle,
    pub draft: CellStyle,
    pub preview_value: CellValue,
    pub preview_is_fallback: bool,
    pub decimal_places: u8,
    pub custom_fmt_text: String,
    pub font_search: String,
    pub border_line: BorderLine,
    pub border_color: Option<ColorRgb>,
}

impl Default for FormatCellsDialogState {
    fn default() -> Self {
        Self {
            open: false,
            tab: FormatCellsTab::Number,
            orig_style: CellStyle::default(),
            draft: CellStyle::default(),
            preview_value: CellValue::Float(125.5),
            preview_is_fallback: true,
            decimal_places: 2,
            custom_fmt_text: "#,##0.00".to_string(),
            font_search: String::new(),
            border_line: BorderLine::Thin,
            border_color: None,
        }
    }
}

pub struct ProtectSheetDialogState {
    pub open: bool,
    pub formulas_only: bool,
    pub password_input: String,
    pub error_msg: String,
}

impl Default for ProtectSheetDialogState {
    fn default() -> Self {
        Self {
            open: false,
            formulas_only: false,
            password_input: String::new(),
            error_msg: String::new(),
        }
    }
}

/// MS Excel 365 Yazdır (`Ctrl+P`) penceresi durumu.
pub struct PrintDialogState {
    pub open: bool,
    pub printers: Vec<String>,
    pub selected_printer: String,
    pub copies: u32,
    /// `0` = Etkin Sayfa, `1` = Tüm Çalışma Kitabı, `2` = Seçim, `3` = Seçili Çalışma Sayfaları
    pub scope_idx: u8,
    /// `0` = Ölçeklendirme Yok (%100), `1` = Tüm Sütunları Tek Sayfaya, `2` = Sayfayı Tek Sayfaya
    pub scaling_idx: u8,
    /// `0` = Tüm Sayfalar, `1` = Geçerli Sayfa, `2` = Özel / Çoklu Sayfa Seçimi (`1, 3, 5-8`)
    pub page_range_mode: u8,
    pub page_range_text: String,
    pub selected_sheet_flags: Vec<bool>,
    pub print_headers: bool,
    pub repeat_header_row: bool,
    pub visible_only: bool,
    pub black_and_white: bool,
    pub header_text: String,
    pub footer_text: String,
    pub preview_page: usize,
    pub last_stage_rect: Option<egui::Rect>,
    pub last_paper_rect: Option<egui::Rect>,
    /// Arka planda yazıcı listesi keşfi (UI thread'i dondurmaz).
    pub printers_rx: Option<std::sync::mpsc::Receiver<Vec<String>>>,
    pub printers_loading: bool,
    /// 60-FPS önbellek: büyük dosyalarda her karede tüm sayfayı taramayı önler.
    pub cached_plan_key: u64,
    pub cached_pages: Vec<anvilgrid_io::html_export::ExcelPrintPagePlan>,
}

impl Default for PrintDialogState {
    fn default() -> Self {
        Self {
            open: false,
            printers: Vec::new(),
            selected_printer: "Varsayılan Yazıcı".to_string(),
            copies: 1,
            scope_idx: 0,
            scaling_idx: 1,
            page_range_mode: 0,
            page_range_text: String::new(),
            selected_sheet_flags: Vec::new(),
            print_headers: false,
            repeat_header_row: true,
            visible_only: true,
            black_and_white: false,
            header_text: String::new(),
            footer_text: String::new(),
            preview_page: 0,
            last_stage_rect: None,
            last_paper_rect: None,
            printers_rx: None,
            printers_loading: false,
            cached_plan_key: 0,
            cached_pages: Vec::new(),
        }
    }
}

pub struct PivotDialogState {
    pub open: bool,
    pub row_col: usize,
    pub use_col_group: bool,
    pub col_col: usize,
    pub val_col: usize,
    pub agg: PivotAgg,
    pub has_header: bool,
}

impl Default for PivotDialogState {
    fn default() -> Self {
        Self {
            open: false,
            row_col: 0,
            use_col_group: false,
            col_col: 1,
            val_col: 1,
            agg: PivotAgg::Sum,
            has_header: true,
        }
    }
}

pub struct ChartDialogState {
    pub open: bool,
    pub title: String,
    pub kind: ChartKind,
    pub label_col: usize,
    pub value_col: usize,
}

impl Default for ChartDialogState {
    fn default() -> Self {
        Self {
            open: false,
            title: "Veri Grafiği".to_string(),
            kind: ChartKind::Bar,
            label_col: 0,
            value_col: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteSpecialMode {
    All,
    ValuesOnly,
    FormulasOnly,
    FormatsOnly,
    AllWithSourceSizes,
    ColumnWidths,
}

#[derive(Clone, Debug)]
pub struct InternalClipboard {
    pub rows: usize,
    pub cols: usize,
    /// `(value, formula, style_id)` satır-öncelikli ızgara
    pub cells: Vec<(CellValue, Option<String>, anvilgrid_core::StyleId)>,
    /// Kopyalama anında OS panosuna yazılan düz metin (dışarıdan başka bir şey kopyalandıysa ayırt etmek için).
    pub plain_text: String,
    /// Kopyalanan bloğun kaynak sol-üst fiziksel `(row, col)` koordinatı (göreli formül kaydırması için).
    pub origin: (usize, usize),
    /// G06: Aktif filtre altında kesintili olabilen her kopyalanmış satırın gerçek fiziksel satır indeksi.
    pub row_phys_origins: Vec<usize>,
    /// Kopyalanan seçim içinde tamamen kalan birleştirilmiş aralıklar: göreli `(r0, c0, r1, c1)`.
    pub merged_ranges: Vec<(usize, usize, usize, usize)>,
    /// Kaynak satır yükseklikleri (varsayılan dışındakiler `Some(px)`).
    pub row_heights: Vec<Option<f32>>,
    /// Kaynak sütun genişlikleri (varsayılan dışındakiler `Some(px)`).
    pub col_widths: Vec<Option<f32>>,
}

pub struct NameManagerDialogState {
    pub open: bool,
    pub new_name: String,
    pub new_ref: String,
    pub error_msg: String,
}

impl Default for NameManagerDialogState {
    fn default() -> Self {
        Self {
            open: false,
            new_name: String::new(),
            new_ref: String::new(),
            error_msg: String::new(),
        }
    }
}

pub struct RowHeightDialogState {
    pub open: bool,
    pub height_str: String,
}

impl Default for RowHeightDialogState {
    fn default() -> Self {
        Self {
            open: false,
            height_str: "22".to_string(),
        }
    }
}

pub struct TableFormatDialogState {
    pub open: bool,
    pub preset: TablePreset,
    pub enable_filter: bool,
}

impl Default for TableFormatDialogState {
    fn default() -> Self {
        Self {
            open: false,
            preset: TablePreset::OfficeBlue,
            enable_filter: true,
        }
    }
}

pub struct HyperlinkDialogState {
    pub open: bool,
    pub phys_row: usize,
    pub col: usize,
    pub url: String,
    pub display_text: String,
}

impl Default for HyperlinkDialogState {
    fn default() -> Self {
        Self {
            open: false,
            phys_row: 0,
            col: 0,
            url: "https://".to_string(),
            display_text: String::new(),
        }
    }
}

pub struct GoalSeekDialogState {
    pub open: bool,
    pub target_ref: String,
    pub goal_str: String,
    pub change_ref: String,
    pub result_msg: String,
    /// G07: Önizleme aşamasında önerilen çözüm `(sheet_idx, change_r, change_c, old_val, new_val, iters)`.
    pub pending_apply: Option<(usize, usize, usize, CellValue, f64, usize)>,
}

impl Default for GoalSeekDialogState {
    fn default() -> Self {
        Self {
            open: false,
            target_ref: String::new(),
            goal_str: "0".to_string(),
            change_ref: String::new(),
            result_msg: String::new(),
            pending_apply: None,
        }
    }
}

#[derive(Default)]
pub struct ErrorAuditDialogState {
    pub open: bool,
    pub errors: Vec<(usize, usize, String)>,
    pub root_groups: Vec<anvilgrid_formula::RootCauseErrorGroup>,
    pub omitted_sum_warnings: Vec<anvilgrid_formula::OmittedSumWarning>,
    pub expanded_groups: Vec<bool>,
}

/// MS Excel "Sil" penceresindeki 4 seçenek.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteCellsMode {
    ShiftLeft,
    ShiftUp,
    EntireRow,
    EntireColumn,
}

/// MS Excel "Ekle" penceresindeki 4 seçenek.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertCellsMode {
    ShiftRight,
    ShiftDown,
    EntireRow,
    EntireColumn,
}

pub struct DeleteCellsDialogState {
    pub open: bool,
    pub mode: DeleteCellsMode,
}

impl Default for DeleteCellsDialogState {
    fn default() -> Self {
        Self {
            open: false,
            mode: DeleteCellsMode::ShiftLeft,
        }
    }
}

pub struct InsertCellsDialogState {
    pub open: bool,
    pub mode: InsertCellsMode,
}

impl Default for InsertCellsDialogState {
    fn default() -> Self {
        Self {
            open: false,
            mode: InsertCellsMode::ShiftDown,
        }
    }
}

pub struct TextToColsDialogState {
    pub open: bool,
    pub col: usize,
    pub delimiter_preset: usize, // 0=;, 1=,, 2=Tab, 3=Space, 4=|, 5=Custom
    pub custom_delim: String,
    pub has_header: bool,
}

impl Default for TextToColsDialogState {
    fn default() -> Self {
        Self {
            open: false,
            col: 0,
            delimiter_preset: 0,
            custom_delim: "-".to_string(),
            has_header: true,
        }
    }
}

pub struct RemoveDupsDialogState {
    pub open: bool,
    pub selected_cols: Vec<bool>,
    pub has_header: bool,
}

impl Default for RemoveDupsDialogState {
    fn default() -> Self {
        Self {
            open: false,
            selected_cols: Vec::new(),
            has_header: true,
        }
    }
}

/// `Veri → Alt Toplam` modal penceresi durumu.
pub struct SubtotalDialogState {
    pub open: bool,
    pub group_col: usize,
    /// `9=Toplam, 1=Ortalama, 3=Say, 5=Min, 4=Maks`
    pub agg_func_code: u8,
    pub target_cols: Vec<bool>,
    pub replace_existing: bool,
    pub error_msg: String,
}

impl Default for SubtotalDialogState {
    fn default() -> Self {
        Self {
            open: false,
            group_col: 0,
            agg_func_code: 9,
            target_cols: Vec::new(),
            replace_existing: true,
            error_msg: String::new(),
        }
    }
}

pub struct ColSummaryDialogState {
    pub open: bool,
    pub col: usize,
    pub summary: ColumnSummary,
}

impl Default for ColSummaryDialogState {
    fn default() -> Self {
        Self {
            open: false,
            col: 0,
            summary: ColumnSummary::default(),
        }
    }
}

pub enum BgTaskResult {
    OpenedWorkbook {
        result: Result<Workbook, String>,
        elapsed_ms: u128,
    },
    RecalcComplete {
        wb: Option<Workbook>,
        report: Option<anvilgrid_formula::RecalcReport>,
        cancelled: bool,
        elapsed_ms: u128,
    },
    SortComplete {
        wb: Option<Workbook>,
        keys_desc: String,
        cancelled: bool,
        elapsed_ms: u128,
    },
}

/// Izgara üzerinde yüzen (sürüklenebilir/boyutlandırılabilir) resim, grafik veya dilimleyici kimliği.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloatingObjId {
    Image(usize),
    Chart(usize),
    Slicer(usize),
}

pub struct AppState {
    pub wb: Workbook,
    pub active_tab: RibbonTab,
    pub selection: Selection,
    pub is_dragging_selection: bool,
    /// Windows uyumlu (≤ 480ms) hücre çift-tık algılama kaydı: `(visual_row, col, egui_time_sec)`.
    pub last_cell_click: Option<(usize, usize, f64)>,
    pub is_row_header_drag: bool,
    pub is_full_row_selection: bool,
    /// `Ctrl+Tık` ile satır başlığından seçilen ek görsel satır indeksleri.
    pub selected_extra_rows: AHashSet<usize>,
    pub is_col_header_drag: bool,
    pub is_full_col_selection: bool,
    /// `Ctrl+A` veya sol-üst Tümünü Seç köşesi aktifse `true` (sanal ufkun kendini şişirmesini ve yanlış `Ctrl+-` satır silmesini önler).
    pub is_select_all: bool,
    /// `Ctrl+Tık` ile sütun başlığından seçilen ek sütun indeksleri.
    pub selected_extra_cols: AHashSet<usize>,

    // Virtual 64-bit scroll offsets (in pixels) so 1M+ rows never suffer f32 precision loss
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub zoom: f32,
    pub show_gridlines: bool,

    // Inline / Formula bar editing
    pub editing: bool,
    /// Doğrudan yazmaya başlayarak (Enter Modu) girildiyse `true`; `F2`/çift-tık/formül çubuğu ile girildiyse `false`.
    pub edit_started_by_typing: bool,
    /// Hücre içi düzenleyicinin son çizilen ekran dikdörtgeni (komşu sütun taşma doğrulaması için).
    pub last_inline_edit_rect: Option<egui::Rect>,
    pub edit_buffer: String,
    pub name_box_buffer: String,
    pub formula_bar_focused: bool,
    /// Formül otomatik tamamlama listesinde seçili öğe indeksi (`↑`/`↓` ile gezinme + `Tab` ile tamamlama).
    pub formula_ac_index: usize,
    pub formula_ac_last_prefix: String,
    /// Otomatik tamamlama veya fareyle hücre seçimi sonrası imleci metnin en sonuna taşı.
    pub formula_cursor_to_end: bool,
    /// Formül düzenlerken fareyle seçilen canlı hücre/aralık başvurusu:
    /// `(byte_start, byte_end, anchor_vr, anchor_col, focus_vr, focus_col)`.
    pub formula_pick_range: Option<(usize, usize, usize, usize, usize, usize)>,
    pub formula_picking_drag: bool,
    /// Açık formül öneri/ipucu penceresinin ekran alanı (imleç çakışmasını ve yanlış kapanmayı önler).
    pub formula_popup_rect: Option<egui::Rect>,
    /// Son çizilen hücre ızgarasının ekran alanı (formül çubuğunda fareyle hücre seçimi için odak koruması).
    pub last_cells_rect: Option<egui::Rect>,
    /// Son çizilen tam ızgara + kaydırma çubuğu alanı (`avail`) ve görünen en büyük satır/sütun (test/diagnostik).
    pub last_grid_avail_rect: Option<egui::Rect>,
    pub last_visible_col_max: usize,
    pub last_visible_row_max: usize,
    /// Sonsuz (Excel 1.048.576 × 16.384) sanal kaydırma ufku — boşta 0 ekstra RAM, kaydırdıkça pürüzsüz büyür.
    pub virtual_row_horizon: usize,
    pub virtual_col_horizon: usize,
    /// Son çizilen sayfa sekme çubuğunun ekran alanı (formül yazarken sayfa değişiminde odak koruması).
    pub last_sheet_tab_bar_rect: Option<egui::Rect>,
    /// Sayfalar arası formül seçerken orijinal formül hücresi: `(origin_sheet_idx, origin_phys_row, origin_col)`.
    pub formula_origin: Option<(usize, usize, usize)>,
    /// Çok satırlı (3 satır / 72px) genişletilebilir formül çubuğu durumu.
    pub formula_bar_expanded: bool,

    // Column & row resizing (with initial snapshot for multi-selection & Ctrl+Z Undo!)
    /// `(ana_sütun, başlangıç_x, Vec<(sütun, ilk_genişlik_px)>)`
    pub resizing_col: Option<(usize, f32, Vec<(usize, f32)>)>,
    /// `(görsel_satır, fiziksel_satır, başlangıç_y, Vec<(fiziksel_satır, ilk_yükseklik_px)>)`
    pub resizing_row: Option<(usize, usize, f32, Vec<(usize, f32)>)>,
    /// 2px sürükleme eşiği aşılana kadar bekleyen sütun/satır boyutlandırma (çift-tık sığdırmayı asla yutmaz!).
    pub pending_col_resize: Option<(usize, f32, Vec<(usize, f32)>)>,
    pub pending_row_resize: Option<(usize, usize, f32, Vec<(usize, f32)>)>,
    /// Gerçek `Ctrl+X` Kes-Taşı kaynağı: `(sheet_idx, vis_r0, vis_r1, c0, c1)` (kesikli çerçeve ile gösterilir).
    pub cut_source_range: Option<(usize, usize, usize, usize, usize)>,
    /// Seçim kenarından sürükleyip hücre bloğu taşıma: `(sr0, sr1, sc0, sc1, target_r0, target_c0)`.
    pub move_cells_drag: Option<(usize, usize, usize, usize, usize, usize)>,
    /// Izgara üstünde yüzen grafik yerleşimleri: `(sheet_idx, chart_idx) -> (x_px, y_px, w_px, h_px)`.
    pub floating_chart_layouts: std::collections::HashMap<(usize, usize), (f32, f32, f32, f32)>,
    /// Gömülü görsel doku önbelleği: `(sheet_idx, img_idx, bytes_len, content_hash) -> egui::TextureHandle`.
    pub image_tex_cache: std::collections::HashMap<(usize, usize, usize, u64), egui::TextureHandle>,
    /// Çözümlenemeyen bozuk gömülü görseller (her karede tekrar `image::load_from_memory` denemesini önler).
    pub image_tex_failed: AHashSet<(usize, usize, usize, u64)>,
    /// Kare-başı performans önbellekleri (Koşullu Biçim, Formül CF sonuçları, Dilimleyici, Grafik, Pivot Filtre, RowMetrics).
    pub cached_cf: Option<((usize, u64, usize, u64), std::sync::Arc<anvilgrid_core::CondFormatCache>)>,
    pub cached_cf_formula: Option<((usize, u64, u64, usize, u64), anvilgrid_core::AHashMap<(usize, usize, usize), bool>)>,
    /// Formül tabanlı CF değerlendirme sayacı (önbellek isabet doğrulama testleri ve diagnostik için).
    pub cf_formula_eval_count: u64,
    pub slicer_unique_cache: std::collections::HashMap<(usize, u32), ((u64, u64), Vec<(String, usize)>)>,
    pub chart_series_cache: std::collections::HashMap<(usize, usize), ((u64, u64, usize, usize, usize, usize), Vec<(String, f64)>)>,
    pub pivot_filter_vals_cache: Option<((usize, usize, u64), Vec<String>)>,
    pub cached_row_metrics: Option<((usize, u64, u64, u32, usize, usize), std::sync::Arc<crate::grid::RowMetrics>)>,
    /// Başlık çubuğundaki Geometric Fold Anvil uygulama simgesi GPU dokusu (bir kez yüklenir).
    pub app_icon_tex: Option<egui::TextureHandle>,
    pub selected_floating_obj: Option<FloatingObjId>,
    /// Yüzen nesne sürükleme/boyutlandırma: `(id, is_resize, start_mouse, init_x, init_y, init_w, init_h)`.
    pub floating_drag: Option<(FloatingObjId, bool, egui::Pos2, f32, f32, f32, f32)>,
    pub show_floating_objects: bool,

    // Popups & Dialogs
    pub filter_popup: Option<FilterPopupState>,
    pub find_dialog: FindDialogState,
    pub sort_dialog: SortDialogState,
    pub text_to_cols_dialog: TextToColsDialogState,
    pub remove_dups_dialog: RemoveDupsDialogState,
    pub col_summary_dialog: ColSummaryDialogState,
    pub subtotal_dialog: SubtotalDialogState,
    pub sheet_picker_open: bool,
    pub sheet_picker_query: String,
    pub unhide_sheets_modal_open: bool,
    pub last_copied_stat: Option<(String, String)>,
    pub cond_fmt_dialog: CondFmtDialogState,
    pub cf_manager_dialog: CfManagerDialogState,
    pub formula_eval_dialog: FormulaEvalDialogState,
    pub watch_window_open: bool,
    pub watch_cells: Vec<WatchEntry>,
    /// El İle (`Manual`) hesaplama modunda değişiklik yapılıp henüz F9 / Şimdi Hesapla çalıştırılmadıysa `true`.
    pub needs_recalc: bool,
    /// Dar ekranda `Giriş` şeridinde taşan ilk grup indeksi (`7` = taşma yok, `6` = Düzenleme, `5` = Hücreler+Düzenleme, `4` = Stiller+Hücreler+Düzenleme).
    pub ribbon_overflow_home_start: usize,
    /// Dar şeritteki `"Daha Fazla »"` düğmesinin son çizim dikdörtgeni.
    pub last_ribbon_overflow_rect: Option<egui::Rect>,
    /// Fare ile üzerine gelinen hücredeki aktif koşullu biçimlendirme kuralı erişilebilir açıklaması.
    pub last_hovered_cf_hint: Option<String>,
    pub scenario_dialog: ScenarioManagerDialogState,
    pub data_table_dialog: DataTableDialogState,
    pub feedback_dialog: crate::feedback::FeedbackDialogState,
    pub last_exported_pdf_path: Option<PathBuf>,
    pub validation_dialog: ValidationDialogState,
    pub comment_dialog: CommentDialogState,
    pub pivot_dialog: PivotDialogState,
    pub active_pivot: Option<ActivePivotConfig>,
    pub pivot_panel_open: bool,
    pub custom_numfmt_dialog: CustomNumFmtDialogState,
    pub chart_dialog: ChartDialogState,
    pub name_manager_dialog: NameManagerDialogState,
    pub row_height_dialog: RowHeightDialogState,
    pub table_format_dialog: TableFormatDialogState,
    pub hyperlink_dialog: HyperlinkDialogState,
    pub goal_seek_dialog: GoalSeekDialogState,
    pub error_audit_dialog: ErrorAuditDialogState,
    pub delete_cells_dialog: DeleteCellsDialogState,
    pub insert_cells_dialog: InsertCellsDialogState,
    pub format_cells_dialog: FormatCellsDialogState,
    pub protect_sheet_dialog: ProtectSheetDialogState,
    pub print_dialog: PrintDialogState,
    /// Son açılan/kaydedilen dosyalar listesi (`Dosya → Son Kullanılanlar`).
    pub recent_files: Vec<PathBuf>,
    /// Çökme / ani kapanma sonrası algılanan Otomatik Kurtarma yedeği.
    pub autorecover_prompt: Option<crate::persistence::AutoRecoverInfo>,
    pub last_autorecover_save: Instant,
    /// En son otomatik kurtarma alınan değişiklik revizyonu (değişmemiş kitap tekrar yazılmaz).
    pub last_autorecovered_rev: u64,
    /// Arka plan Otomatik Kurtarma yazımı sürüyorsa `true`.
    pub autorecover_in_flight: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Bölünmüş Görünüm (`Görünüm → Böl / Split View`).
    pub split_view_enabled: bool,
    pub split_scroll_y: f64,
    pub split_ratio: f32,
    /// v9.5.0: Senkronize İki Sayfa Yan Yana Görünüm.
    pub side_by_side_enabled: bool,
    pub side_by_side_sheet_idx: usize,
    pub side_by_side_ratio: f32,
    pub side_by_side_sync_scroll: bool,
    pub side_by_side_scroll_x: f64,
    pub side_by_side_scroll_y: f64,
    pub side_by_side_selection: Selection,
    pub side_by_side_is_full_row_selection: bool,
    pub side_by_side_is_full_col_selection: bool,
    pub side_by_side_is_select_all: bool,
    pub side_by_side_selected_extra_rows: AHashSet<usize>,
    pub side_by_side_selected_extra_cols: AHashSet<usize>,
    pub side_by_side_virtual_row_horizon: usize,
    pub side_by_side_virtual_col_horizon: usize,
    pub side_by_side_active_pane: bool,
    pub side_by_side_editing_right: bool,
    pub side_by_side_in_right_draw: bool,
    /// Formül denetleme okları: `(from_phys_r, from_c), (to_phys_r, to_c), is_dependent`
    pub audit_arrows: Vec<((usize, usize), (usize, usize), bool)>,
    /// G13: Çapraz sayfa etkileyen başvurular (tıklanabilir şerit için).
    pub cross_sheet_precedents: Vec<anvilgrid_formula::PrecedentDetail>,
    /// G04: Farklı sekmelere ardışık tıklamada yanlışlıkla yeniden adlandırmayı önlemek için son tıklanan sekme indeksi.
    pub last_clicked_sheet_tab: Option<usize>,
    /// G08: Son giriş veri doğrulama hatasıyla reddedildiyse sonraki geçerli girişte durum mesajını temizle.
    pub last_validation_error: bool,
    pub paste_special_open: bool,
    pub paste_special_mode: PasteSpecialMode,
    pub paste_special_transpose: bool,
    pub internal_clipboard: Option<InternalClipboard>,
    pub large_copy_warning: Option<LargeCopyWarningState>,
    pub last_paste_ctx: Option<LastPasteContext>,
    pub smart_paste_menu_open: bool,
    pub debit_credit_dialog: DebitCreditDialogState,
    pub vat_tevkifat_dialog: VatTevkifatDialogState,
    pub saved_style_name_input: String,
    pub compare_sheets_dialog: CompareSheetsDialogState,
    pub formula_overwrite_guard: bool,
    pub pending_formula_overwrite: Option<PendingFormulaOverwrite>,
    pub text_numbers_dialog: TextNumbersDialogState,
    pub cached_text_num_count: usize,
    pub highlight_active_crosshair: bool,
    pub bg_progress: Option<ActiveBgProgress>,
    pub charts_window_open: bool,
    pub active_chart_idx: usize,
    pub command_palette_open: bool,
    pub command_palette_query: String,
    pub confirm_delete_filtered_open: bool,
    pub confirm_close_open: bool,
    pub pending_dirty_action: PendingDirtyAction,
    pub allow_close_confirmed: bool,
    pub rename_sheet_modal: Option<(usize, String)>,

    // Doldurma Tutamacı (Fill Handle) ve Veri Doğrulama Liste Açılırı
    /// `(src_r0, src_r1, src_c0, src_c1, target_r, target_c)`
    pub fill_handle_drag: Option<(usize, usize, usize, usize, usize, usize)>,
    pub last_fill_preview_rect: Option<egui::Rect>,
    pub validation_dropdown_cell: Option<(usize, usize, egui::Pos2)>,
    pub context_menu: Option<ContextMenuState>,
    /// Her sağ tık menüsü açılışında artan monotonik sayaç (`ScrollArea` üstten açılış garantisi).
    pub context_menu_open_seq: u64,
    /// Sağ tık menüsünde şu anda açık olan alt menü (Özel Yapıştır / Ekle / Sil / Temizle / Sırala).
    pub context_menu_submenu: Option<crate::context_menu::ContextSubmenu>,

    // Cached Status Bar stats
    pub cached_stats: SelectionStats,
    pub stats_dirty: bool,
    pub status_message: String,
    pub last_ram_mb: f64,
    pub last_est_heap_mb: f64,
    pub last_ram_check: Instant,
    /// Duyarlı yerleşim (responsive) sıfır-çakışma doğrulama ölçümleri: `(sol_bitis_x, sag_baslangic_x)`.
    pub last_top_bar_bounds: (f32, f32),
    pub last_status_bar_bounds: (f32, f32),

    // Background I/O channel
    pub busy_label: Option<String>,
    pub bg_tx: Sender<BgTaskResult>,
    pub bg_rx: Receiver<BgTaskResult>,

    // Auto-updater state
    pub update_tx: Sender<UpdateEvent>,
    pub update_rx: Receiver<UpdateEvent>,
    pub available_update: Option<ReleaseInfo>,
    pub update_modal_open: bool,
    pub update_status: String,
    pub updating_now: bool,

    // Kalıcı Uygulama Ayarları (`settings.json`) & Ayarlar Penceresi
    pub settings: crate::persistence::AppSettings,
    pub settings_open: bool,
    pub settings_category: crate::settings::SettingsCategory,

    // Görünüm, font ve biçimlendirme tercihleri
    pub fonts: SystemFontManager,
    pub theme_mode: ThemeMode,
    pub theme_dirty: bool,
    pub show_formula_bar: bool,
    pub show_headers: bool,
    pub turkish_formulas: bool,
    pub show_formulas: bool,
    pub fx_dialog_open: bool,
    pub fx_search: String,
    pub fx_category: String,
    pub stats_modal_open: bool,
    pub shortcuts_modal_open: bool,
    pub quick_analysis_open: bool,
    pub page_break_preview: bool,
    pub keytips_active: bool,
    pub alt_held_alone: bool,
    pub last_fill_color: ColorRgb,
    pub last_font_color: ColorRgb,
    pub last_border_color: Option<ColorRgb>,
    pub font_search_query: String,
    pub font_size_input: String,
    pub font_size_input_editing: bool,
    pub format_painter_style: Option<CellStyle>,
    pub active_ribbon_popup: Option<RibbonPopup>,
    pub ribbon_popup_just_opened: bool,
    pub ribbon_popup_trigger_rect: Option<egui::Rect>,
}

impl AppState {
    pub fn new(fonts: SystemFontManager) -> Self {
        let (bg_tx, bg_rx) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let mut s = Self {
            wb: Workbook::new_empty(),
            active_tab: RibbonTab::Home,
            selection: Selection::default(),
            is_dragging_selection: false,
            last_cell_click: None,
            is_row_header_drag: false,
            is_full_row_selection: false,
            selected_extra_rows: AHashSet::new(),
            is_col_header_drag: false,
            is_full_col_selection: false,
            is_select_all: false,
            selected_extra_cols: AHashSet::new(),
            scroll_x: 0.0,
            scroll_y: 0.0,
            zoom: 1.0,
            show_gridlines: true,
            editing: false,
            edit_started_by_typing: false,
            last_inline_edit_rect: None,
            edit_buffer: String::new(),
            name_box_buffer: "A1".to_string(),
            formula_bar_focused: false,
            formula_ac_index: 0,
            formula_ac_last_prefix: String::new(),
            formula_cursor_to_end: false,
            formula_pick_range: None,
            formula_picking_drag: false,
            formula_popup_rect: None,
            last_cells_rect: None,
            last_grid_avail_rect: None,
            last_visible_col_max: 0,
            last_visible_row_max: 0,
            virtual_row_horizon: crate::grid::BASE_VIRTUAL_ROWS,
            virtual_col_horizon: crate::grid::BASE_VIRTUAL_COLS,
            last_sheet_tab_bar_rect: None,
            formula_origin: None,
            formula_bar_expanded: false,
            resizing_col: None,
            resizing_row: None,
            pending_col_resize: None,
            pending_row_resize: None,
            cut_source_range: None,
            move_cells_drag: None,
            floating_chart_layouts: std::collections::HashMap::new(),
            image_tex_cache: std::collections::HashMap::new(),
            image_tex_failed: AHashSet::new(),
            cached_cf: None,
            cached_cf_formula: None,
            cf_formula_eval_count: 0,
            slicer_unique_cache: std::collections::HashMap::new(),
            chart_series_cache: std::collections::HashMap::new(),
            pivot_filter_vals_cache: None,
            cached_row_metrics: None,
            app_icon_tex: None,
            selected_floating_obj: None,
            floating_drag: None,
            show_floating_objects: true,
            filter_popup: None,
            find_dialog: FindDialogState::default(),
            sort_dialog: SortDialogState::default(),
            text_to_cols_dialog: TextToColsDialogState::default(),
            remove_dups_dialog: RemoveDupsDialogState::default(),
            col_summary_dialog: ColSummaryDialogState::default(),
            subtotal_dialog: SubtotalDialogState::default(),
            sheet_picker_open: false,
            sheet_picker_query: String::new(),
            unhide_sheets_modal_open: false,
            last_copied_stat: None,
            cond_fmt_dialog: CondFmtDialogState::default(),
            cf_manager_dialog: CfManagerDialogState::default(),
            formula_eval_dialog: FormulaEvalDialogState::default(),
            watch_window_open: false,
            watch_cells: Vec::new(),
            needs_recalc: false,
            ribbon_overflow_home_start: 7,
            last_ribbon_overflow_rect: None,
            last_hovered_cf_hint: None,
            scenario_dialog: ScenarioManagerDialogState::default(),
            data_table_dialog: DataTableDialogState::default(),
            feedback_dialog: crate::feedback::FeedbackDialogState::default(),
            last_exported_pdf_path: None,
            validation_dialog: ValidationDialogState::default(),
            comment_dialog: CommentDialogState::default(),
            pivot_dialog: PivotDialogState::default(),
            active_pivot: None,
            pivot_panel_open: false,
            custom_numfmt_dialog: CustomNumFmtDialogState::default(),
            chart_dialog: ChartDialogState::default(),
            name_manager_dialog: NameManagerDialogState::default(),
            row_height_dialog: RowHeightDialogState::default(),
            table_format_dialog: TableFormatDialogState::default(),
            hyperlink_dialog: HyperlinkDialogState::default(),
            goal_seek_dialog: GoalSeekDialogState::default(),
            error_audit_dialog: ErrorAuditDialogState::default(),
            delete_cells_dialog: DeleteCellsDialogState::default(),
            insert_cells_dialog: InsertCellsDialogState::default(),
            format_cells_dialog: FormatCellsDialogState::default(),
            protect_sheet_dialog: ProtectSheetDialogState::default(),
            print_dialog: PrintDialogState::default(),
            recent_files: Vec::new(),
            autorecover_prompt: None,
            last_autorecover_save: Instant::now(),
            last_autorecovered_rev: 0,
            autorecover_in_flight: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            split_view_enabled: false,
            split_scroll_y: 0.0,
            split_ratio: 0.5,
            side_by_side_enabled: false,
            side_by_side_sheet_idx: 0,
            side_by_side_ratio: 0.5,
            side_by_side_sync_scroll: true,
            side_by_side_scroll_x: 0.0,
            side_by_side_scroll_y: 0.0,
            side_by_side_selection: Selection::default(),
            side_by_side_is_full_row_selection: false,
            side_by_side_is_full_col_selection: false,
            side_by_side_is_select_all: false,
            side_by_side_selected_extra_rows: AHashSet::new(),
            side_by_side_selected_extra_cols: AHashSet::new(),
            side_by_side_virtual_row_horizon: crate::grid::BASE_VIRTUAL_ROWS,
            side_by_side_virtual_col_horizon: crate::grid::BASE_VIRTUAL_COLS,
            side_by_side_active_pane: false,
            side_by_side_editing_right: false,
            side_by_side_in_right_draw: false,
            audit_arrows: Vec::new(),
            cross_sheet_precedents: Vec::new(),
            last_clicked_sheet_tab: None,
            last_validation_error: false,
            paste_special_open: false,
            paste_special_mode: PasteSpecialMode::ValuesOnly,
            paste_special_transpose: false,
            internal_clipboard: None,
            large_copy_warning: None,
            last_paste_ctx: None,
            smart_paste_menu_open: false,
            debit_credit_dialog: DebitCreditDialogState::default(),
            vat_tevkifat_dialog: VatTevkifatDialogState::default(),
            saved_style_name_input: String::new(),
            compare_sheets_dialog: CompareSheetsDialogState::default(),
            formula_overwrite_guard: false,
            pending_formula_overwrite: None,
            text_numbers_dialog: TextNumbersDialogState::default(),
            cached_text_num_count: 0,
            highlight_active_crosshair: false,
            bg_progress: None,
            charts_window_open: false,
            active_chart_idx: 0,
            command_palette_open: false,
            command_palette_query: String::new(),
            confirm_delete_filtered_open: false,
            confirm_close_open: false,
            pending_dirty_action: PendingDirtyAction::None,
            allow_close_confirmed: false,
            rename_sheet_modal: None,
            fill_handle_drag: None,
            last_fill_preview_rect: None,
            validation_dropdown_cell: None,
            context_menu: None,
            context_menu_open_seq: 0,
            context_menu_submenu: None,
            cached_stats: SelectionStats::default(),
            stats_dirty: true,
            status_message: "Hazır — Dosya açmak için Ctrl+O veya sürükleyip bırakın".to_string(),
            last_ram_mb: 0.0,
            last_est_heap_mb: 0.0,
            last_ram_check: Instant::now(),
            last_top_bar_bounds: (0.0, 9999.0),
            last_status_bar_bounds: (0.0, 9999.0),
            busy_label: None,
            bg_tx,
            bg_rx,
            update_tx,
            update_rx,
            available_update: None,
            update_modal_open: false,
            update_status: String::new(),
            updating_now: false,
            settings: crate::persistence::AppSettings::default(),
            settings_open: false,
            settings_category: crate::settings::SettingsCategory::General,
            fonts,
            theme_mode: ThemeMode::Dark,
            theme_dirty: true,
            show_formula_bar: true,
            show_headers: true,
            turkish_formulas: true,
            show_formulas: false,
            fx_dialog_open: false,
            fx_search: String::new(),
            fx_category: "Tümü".to_string(),
            stats_modal_open: false,
            shortcuts_modal_open: false,
            quick_analysis_open: false,
            page_break_preview: false,
            keytips_active: false,
            alt_held_alone: false,
            last_fill_color: ColorRgb::new(255, 242, 204),
            last_font_color: ColorRgb::new(255, 80, 80),
            last_border_color: None,
            font_search_query: String::new(),
            font_size_input: "11".to_string(),
            font_size_input_editing: false,
            format_painter_style: None,
            active_ribbon_popup: None,
            ribbon_popup_just_opened: false,
            ribbon_popup_trigger_rect: None,
        };
        s.refresh_ram_usage();
        s
    }

    /// Aktif seçili hücrenin güncel stilini döndürür (Ribbon düğmelerinin canlı durumu için).
    pub fn active_cell_style(&self) -> CellStyle {
        let s_idx = self.wb.active_sheet;
        let sheet = &self.wb.sheets[s_idx];
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let pr = sheet.visual_to_physical_row(vr);
        let sid = sheet.get_style_id(pr, col);
        self.wb.style_table.get(sid).clone()
    }

    /// Seçili aralığın güvenli biçimlendirme sınırlarını hesaplar:
    /// - Tam satır / tam sütun / Ctrl+A gibi devasa sanal seçimlerde veri sınırına kıstırır (0 ekstra RAM!).
    /// - Kullanıcının bilinçli seçtiği sınırlı sanal hücre/aralıklarda (ör. `AZ250` veya `AZ250:BB260`)
    ///   `ensure_dimensions` ile tembel olarak boyutları açar.
    fn resolve_style_selection_bounds(
        &mut self,
        s_idx: usize,
    ) -> Option<(usize, usize, usize, usize)> {
        let (r0, r1, c0, c1) = self.selection.normalized();
        let has_filter = self.wb.sheets[s_idx].filter.has_active_rules();
        let data_rows = self.wb.sheets[s_idx].row_count;
        let data_cols = self.wb.sheets[s_idx].col_count();

        if has_filter {
            let vis_total = self.wb.sheets[s_idx].filter.visible_row_count(data_rows);
            let end_r = r1.min(vis_total.saturating_sub(1)).min(r0 + 100_000);
            let is_select_all = r0 == 0 && c0 == 0 && r1 >= vis_total.saturating_sub(1) && c1 >= data_cols;
            let huge_c = self.is_full_row_selection
                || is_select_all
                || (c0 == 0 && c1 >= data_cols && (c1 - c0) >= 200);
            let end_c = if huge_c {
                c1.min(data_cols.saturating_sub(1))
            } else {
                c1.min(crate::grid::EXCEL_MAX_COLS - 1)
            };
            if r0 > end_r || c0 > end_c {
                return None;
            }
            let cell_count = (end_r - r0 + 1).saturating_mul(end_c - c0 + 1);
            if end_c >= data_cols && cell_count <= 200_000 {
                self.wb.sheets[s_idx].ensure_dimensions(data_rows, end_c + 1);
            }
            return Some((r0, end_r, c0, end_c));
        }

        let is_select_all = self.is_select_all
            || (r0 == 0 && c0 == 0 && r1 >= data_rows && c1 >= data_cols);
        let huge_r = self.is_full_col_selection
            || is_select_all
            || (r0 == 0 && r1 >= data_rows && (r1 - r0) >= 500);
        let huge_c = self.is_full_row_selection
            || is_select_all
            || (c0 == 0 && c1 >= data_cols && (c1 - c0) >= 200);
        let end_r = if huge_r {
            r1.min(data_rows.saturating_sub(1)).min(r0 + 100_000)
        } else {
            r1.min(crate::grid::EXCEL_MAX_ROWS - 1).min(r0 + 100_000)
        };
        let end_c = if huge_c {
            c1.min(data_cols.saturating_sub(1))
        } else {
            c1.min(crate::grid::EXCEL_MAX_COLS - 1)
        };
        if r0 > end_r || c0 > end_c {
            return None;
        }
        let cell_count = (end_r - r0 + 1).saturating_mul(end_c - c0 + 1);
        if (end_r >= data_rows || end_c >= data_cols) && cell_count <= 200_000 {
            self.wb.sheets[s_idx].ensure_dimensions(end_r + 1, end_c + 1);
        } else if end_r >= data_rows || end_c >= data_cols {
            let clamped_r = end_r.min(data_rows.saturating_sub(1));
            let clamped_c = end_c.min(data_cols.saturating_sub(1));
            if r0 > clamped_r || c0 > clamped_c {
                return None;
            }
            return Some((r0, clamped_r, c0, clamped_c));
        }
        Some((r0, end_r, c0, end_c))
    }

    /// Seçili tüm hücre aralığına (filtreli görünümde yalnızca görünür satırlara) stil değişikliği uygular
    /// ve tek bir `Ctrl+Z` / `Ctrl+Y` geri alma kaydı oluşturur (Biçim Boyacısı ve sayfa koruması destekli!).
    pub fn apply_style_to_selection(&mut self, mutate: impl Fn(&mut CellStyle)) {
        let s_idx = self.wb.active_sheet;
        let Some((r0, end_r, c0, end_c)) = self.resolve_style_selection_bounds(s_idx) else {
            return;
        };
        let is_protected = self.wb.sheets[s_idx].protected;
        let mut changes = Vec::new();
        let mut skipped_locked = 0usize;
        for vr in r0..=end_r {
            if let Some(pr) = self.wb.sheets[s_idx].filter.physical_row(vr) {
                if !is_protected {
                    self.wb.apply_style_to_range_collecting(
                        s_idx,
                        pr,
                        pr,
                        c0,
                        end_c,
                        &mutate,
                        &mut changes,
                        true,
                    );
                } else {
                    for c in c0..=end_c {
                        if self.wb.is_cell_locked(s_idx, pr, c) {
                            skipped_locked += 1;
                            continue;
                        }
                        self.wb.apply_style_to_range_collecting(
                            s_idx,
                            pr,
                            pr,
                            c,
                            c,
                            &mutate,
                            &mut changes,
                            true,
                        );
                    }
                }
            }
        }
        if !changes.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetStylesBatch {
                    sheet_idx: s_idx,
                    changes,
                });
        } else if skipped_locked > 0 {
            self.status_message =
                "Sayfa korumalı! Kilitli hücrelerin biçimi değiştirilemez (Gözden Geçir → Korumayı Kaldır)."
                    .to_string();
        }
    }

    /// Seçili aralığın yalnızca dış çerçevesine (Üst/Alt/Sol/Sağ) kenarlık çizer (MS Excel Dış Kenarlık)
    /// ve `Ctrl+Z` / `Ctrl+Y` geri alma kaydı oluşturur.
    pub fn apply_outside_border(&mut self, line: BorderLine, color: Option<ColorRgb>) {
        let s_idx = self.wb.active_sheet;
        let Some((r0, end_r, c0, end_c)) = self.resolve_style_selection_bounds(s_idx) else {
            return;
        };
        let mut changes = Vec::new();
        let mut skipped_locked = 0usize;
        for vr in r0..=end_r {
            let Some(pr) = self.wb.sheets[s_idx].filter.physical_row(vr) else {
                continue;
            };
            for c in c0..=end_c {
                let is_top = vr == r0;
                let is_bot = vr == end_r;
                let is_left = c == c0;
                let is_right = c == end_c;
                if is_top || is_bot || is_left || is_right {
                    if self.wb.is_cell_locked(s_idx, pr, c) {
                        skipped_locked += 1;
                        continue;
                    }
                    self.wb.apply_style_to_range_collecting(
                        s_idx,
                        pr,
                        pr,
                        c,
                        c,
                        |st| {
                            if is_top {
                                st.borders.top = line;
                            }
                            if is_bot {
                                st.borders.bottom = line;
                            }
                            if is_left {
                                st.borders.left = line;
                            }
                            if is_right {
                                st.borders.right = line;
                            }
                            if line.is_visible() {
                                st.borders.color = color;
                            }
                        },
                        &mut changes,
                        true,
                    );
                }
            }
        }
        if !changes.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetStylesBatch {
                    sheet_idx: s_idx,
                    changes,
                });
        } else if skipped_locked > 0 {
            self.status_message =
                "Sayfa korumalı! Kilitli hücrelere kenarlık uygulanamadı (Gözden Geçir → Korumayı Kaldır)."
                    .to_string();
        }
    }

    fn is_cell_completely_empty(&self, s_idx: usize, pr: usize, col: usize) -> bool {
        let val = self.wb.sheets[s_idx].get_cell(pr, col, &self.wb.string_pool);
        matches!(val, CellValue::Empty)
            && !self.wb.sheets[s_idx]
                .formulas
                .contains_key(&(pr as u32, col as u32))
    }

    fn find_first_empty_vis_row_below(&mut self, s_idx: usize, start_vr: usize, col: usize) -> usize {
        let mut vr = start_vr;
        loop {
            let total_rows = self.wb.sheets[s_idx].row_count;
            let vis_total = self.wb.sheets[s_idx].filter.visible_row_count(total_rows);
            if vr >= vis_total {
                let needed = vr + 16;
                let cur_cols = self.wb.sheets[s_idx].col_count().max(col + 1);
                self.wb.sheets[s_idx].ensure_dimensions(needed, cur_cols);
                if self.wb.sheets[s_idx].filter.has_active_rules() {
                    return start_vr;
                }
            }
            let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
            if self.is_cell_completely_empty(s_idx, pr, col) {
                return vr;
            }
            vr += 1;
            if vr > start_vr + 10_000 {
                return start_vr;
            }
        }
    }

    fn find_first_empty_col_right(&mut self, s_idx: usize, vr: usize, start_col: usize) -> usize {
        let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
        let mut c = start_col;
        loop {
            let cur_rows = self.wb.sheets[s_idx].row_count.max(pr + 1);
            if c >= self.wb.sheets[s_idx].col_count() {
                self.wb.sheets[s_idx].ensure_dimensions(cur_rows, c + 4);
            }
            if self.is_cell_completely_empty(s_idx, pr, c) {
                return c;
            }
            c += 1;
            if c > start_col + 256 {
                return start_col;
            }
        }
    }

    fn build_aggregate_formula_parts(&self, mode: &str, filter_active: bool) -> (String, String) {
        if filter_active {
            let code = match mode {
                "AVG" => 101,
                "COUNT" => 102,
                "MAX" => 104,
                "MIN" => 105,
                _ => 109,
            };
            let canonical_prefix = format!("=SUBTOTAL({code}, ");
            let disp_prefix = if self.turkish_formulas {
                format!("=ALTTOPLAM({code}; ")
            } else {
                canonical_prefix.clone()
            };
            (canonical_prefix, disp_prefix)
        } else {
            let (en, tr) = match mode {
                "AVG" => ("AVERAGE", "ORTALAMA"),
                "COUNT" => ("COUNT", "BAĞ_DEĞ_SAY"),
                "MAX" => ("MAX", "MAK"),
                "MIN" => ("MIN", "MİN"),
                _ => ("SUM", "TOPLA"),
            };
            let canonical_prefix = format!("={en}(");
            let disp_prefix = format!("={}(", if self.turkish_formulas { tr } else { en });
            (canonical_prefix, disp_prefix)
        }
    }

    /// Otomatik Özet (Toplam / Ortalama / Say / Min / Mak):
    /// - Çoklu hücre seçiliyse mevcut sayıları ASLA bozmadan alttaki (veya tek satırda sağdaki) ilk boş hücreye yazar.
    /// - Tek hücre seçiliyse canlı önizleme + renkli/kesikli aralık vurgusu ile düzenleme moduna girer;
    ///   kullanıcı fareyle aralığı manuel seçebilir ve Enter (veya tekrar Otomatik Toplam) ile onaylar!
    pub fn insert_quick_aggregate(&mut self, mode: &str) {
        // Zaten aktif formül düzenleme modundayken tekrar Otomatik Toplam'a basılırsa onayla!
        if (self.editing || self.formula_bar_focused)
            && self.edit_buffer.trim_start().starts_with('=')
        {
            self.commit_edit();
            return;
        }

        let s_idx = self.wb.active_sheet;
        let (r0, r1, c0, c1) = self.selection.normalized();
        let filter_active = self.wb.sheets[s_idx].filter.has_active_rules();
        let (canonical_prefix, disp_prefix) = self.build_aggregate_formula_parts(mode, filter_active);

        // 1. ÇOKLU HÜCRE SEÇİMİ: Mevcut sayıları koru ve boş olan alttaki (veya tek satırda sağdaki) hücreye topla!
        if r1 > r0 || c1 > c0 {
            let mut batch_changes = Vec::new();
            let mut last_target: Option<(usize, usize, String)> = None;
            let mut skipped_locked = 0usize;

            if r1 > r0 {
                // Dikey veya 2B seçim: her sütun için altındaki ilk boş hücreye topla
                for col in c0..=c1 {
                    let bottom_pr = self.wb.sheets[s_idx].visual_to_physical_row(r1);
                    let bottom_empty = self.is_cell_completely_empty(s_idx, bottom_pr, col);
                    let (src_end_vr, target_vr) = if bottom_empty && r1 > r0 {
                        (r1 - 1, r1)
                    } else {
                        (r1, self.find_first_empty_vis_row_below(s_idx, r1 + 1, col))
                    };
                    let pr_start = self.wb.sheets[s_idx].visual_to_physical_row(r0);
                    let pr_end = self.wb.sheets[s_idx]
                        .visual_to_physical_row(src_end_vr);
                    let (lo, hi) = (pr_start.min(pr_end), pr_start.max(pr_end));
                    let col_l = col_index_to_letters(col);
                    let range = format!("{col_l}{}:{col_l}{}", lo + 1, hi + 1);
                    let canonical = format!("{canonical_prefix}{range})");
                    let target_pr = self.wb.sheets[s_idx]
                        .visual_to_physical_row(target_vr);
                    if self.wb.is_cell_locked(s_idx, target_pr, col) {
                        skipped_locked += 1;
                        continue;
                    }

                    let old = self.wb.sheets[s_idx].get_cell(target_pr, col, &self.wb.string_pool);
                    let old_formula = self.wb.sheets[s_idx]
                        .formulas
                        .get(&(target_pr as u32, col as u32))
                        .cloned();
                    let sid = self.wb.sheets[s_idx].get_style_id(target_pr, col);
                    self.wb.sheets[s_idx]
                        .formulas
                        .insert((target_pr as u32, col as u32), canonical.clone());
                    batch_changes.push((
                        target_pr,
                        col,
                        old,
                        CellValue::Empty,
                        sid,
                        sid,
                        old_formula,
                        Some(canonical.clone()),
                    ));
                    last_target = Some((target_vr, col, canonical));
                }
            } else {
                // Tek satır çoklu sütun (r0 == r1, c1 > c0): sağdaki ilk boş hücreye topla
                let pr = self.wb.sheets[s_idx].visual_to_physical_row(r0);
                let right_empty = self.is_cell_completely_empty(s_idx, pr, c1);
                let (src_end_c, target_col) = if right_empty && c1 > c0 {
                    (c1 - 1, c1)
                } else {
                    (c1, self.find_first_empty_col_right(s_idx, r0, c1 + 1))
                };
                if self.wb.is_cell_locked(s_idx, pr, target_col) {
                    self.status_message =
                        "Sayfa korumalı! Kilitli hedef hücreye Otomatik Özet eklenemedi."
                            .to_string();
                    return;
                }
                let c_lo = col_index_to_letters(c0);
                let c_hi = col_index_to_letters(src_end_c);
                let range = format!("{c_lo}{}:{c_hi}{}", pr + 1, pr + 1);
                let canonical = format!("{canonical_prefix}{range})");

                let old = self.wb.sheets[s_idx].get_cell(pr, target_col, &self.wb.string_pool);
                let old_formula = self.wb.sheets[s_idx]
                    .formulas
                    .get(&(pr as u32, target_col as u32))
                    .cloned();
                let sid = self.wb.sheets[s_idx].get_style_id(pr, target_col);
                self.wb.sheets[s_idx]
                    .formulas
                    .insert((pr as u32, target_col as u32), canonical.clone());
                batch_changes.push((
                    pr,
                    target_col,
                    old,
                    CellValue::Empty,
                    sid,
                    sid,
                    old_formula,
                    Some(canonical.clone()),
                ));
                last_target = Some((r0, target_col, canonical));
            }

            if !batch_changes.is_empty() {
                self.wb.bump_formula_version();
                self.wb.dirty = true;
                self.recalc_if_needed();
                for ch in &mut batch_changes {
                    ch.3 = self.wb.sheets[s_idx].get_cell(ch.0, ch.1, &self.wb.string_pool);
                }
                self.wb.undo_stack.push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes: batch_changes,
                });
                if let Some((tvr, tcol, canonical)) = last_target {
                    self.selection.set_single(tvr, tcol);
                    self.sync_formula_bar_from_selection();
                    let disp =
                        anvilgrid_formula::format_formula_for_display(&canonical, self.turkish_formulas);
                    self.status_message = format!("Canlı formül eklendi: {}", disp);
                }
            } else if skipped_locked > 0 {
                self.status_message =
                    "Sayfa korumalı! Kilitli hedef hücrelere Otomatik Özet eklenemedi.".to_string();
            }
            return;
        }

        // 2. TEK HÜCRE SEÇİMİ: Mevcut dolu sayı hücresinin üzerine ASLA yazma; boşsa burada, doluysa altındaki boş hücrede
        // canlı görsel aralık seçimi (mavi kesikli çerçeve + elle sürükleyip değiştirme) başlat!
        let col = c0;
        let cur_pr = self.wb.sheets[s_idx].visual_to_physical_row(r0);
        let target_vr = if self.is_cell_completely_empty(s_idx, cur_pr, col) {
            r0
        } else {
            self.find_first_empty_vis_row_below(s_idx, r0 + 1, col)
        };
        let target_pr_chk = self.wb.sheets[s_idx].visual_to_physical_row(target_vr);
        if self.wb.is_cell_locked(s_idx, target_pr_chk, col) {
            self.status_message =
                "Sayfa korumalı! Kilitli hücreye Otomatik Özet eklenemedi.".to_string();
            return;
        }

        // Üstteki ardışık sayısal aralığı tara
        let mut first_v: Option<(usize, usize)> = None; // (vr, pr)
        let mut last_v: Option<(usize, usize)> = None;
        for r in (0..target_vr).rev() {
            let Some(pr) = self.wb.sheets[s_idx].filter.physical_row(r) else {
                continue;
            };
            if self.wb.sheets[s_idx]
                .columns
                .get(col)
                .and_then(|c| c.get_numeric(pr))
                .is_some()
            {
                if last_v.is_none() {
                    last_v = Some((r, pr));
                }
                first_v = Some((r, pr));
            } else if last_v.is_some() {
                break;
            }
        }

        // Üstte sayı yoksa soldaki ardışık sayısal aralığı tara
        let mut horiz_range: Option<(usize, usize, usize)> = None; // (c_start, c_end, pr)
        if first_v.is_none() && col > 0 {
            let target_pr = self.wb.sheets[s_idx]
                .visual_to_physical_row(target_vr);
            let mut lc: Option<usize> = None;
            let mut fc: Option<usize> = None;
            for c in (0..col).rev() {
                if self.wb.sheets[s_idx]
                    .columns
                    .get(c)
                    .and_then(|cc| cc.get_numeric(target_pr))
                    .is_some()
                {
                    if lc.is_none() {
                        lc = Some(c);
                    }
                    fc = Some(c);
                } else if lc.is_some() {
                    break;
                }
            }
            if let (Some(c_start), Some(c_end)) = (fc, lc) {
                horiz_range = Some((c_start, c_end, target_pr));
            }
        }

        self.selection.set_single(target_vr, col);
        self.editing = true;
        self.edit_started_by_typing = false;
        self.formula_bar_focused = false;
        self.formula_picking_drag = false;
        self.formula_ac_index = 0;

        if let (Some((vr0, pr0)), Some((vr1, pr1))) = (first_v, last_v) {
            let col_l = col_index_to_letters(col);
            let range = format!("{col_l}{}:{col_l}{}", pr0 + 1, pr1 + 1);
            let b0 = disp_prefix.len();
            let b1 = b0 + range.len();
            self.edit_buffer = format!("{disp_prefix}{range})");
            self.formula_pick_range = Some((b0, b1, vr0, col, vr1, col));
            self.formula_cursor_to_end = true;
            self.status_message = format!(
                "Seçili aralık ({range}) — Enter ile onayla veya fareyle farklı hücreleri sürükleyip seç"
            );
        } else if let Some((cs, ce, pr)) = horiz_range {
            let range = format!(
                "{}{}:{}{}",
                col_index_to_letters(cs),
                pr + 1,
                col_index_to_letters(ce),
                pr + 1
            );
            let b0 = disp_prefix.len();
            let b1 = b0 + range.len();
            self.edit_buffer = format!("{disp_prefix}{range})");
            self.formula_pick_range = Some((b0, b1, target_vr, cs, target_vr, ce));
            self.formula_cursor_to_end = true;
            self.status_message = format!(
                "Seçili aralık ({range}) — Enter ile onayla veya fareyle farklı hücreleri sürükleyip seç"
            );
        } else {
            self.edit_buffer = format!("{disp_prefix})");
            self.formula_pick_range = None;
            self.formula_cursor_to_end = true;
            self.status_message =
                "Toplanacak hücreleri fareyle seçip Enter'a basın".to_string();
        }
    }

    pub fn palette(&self) -> ExcelPalette {
        ExcelPalette::for_mode(self.theme_mode)
    }

    /// Gömülü `assets/anvilgrid_icon.png` (Geometric Fold Anvil) uygulama simgesini GPU dokusu olarak önbellekler.
    pub fn ensure_app_icon_tex(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        if self.app_icon_tex.is_none() {
            const ICON_PNG: &[u8] = include_bytes!("../assets/anvilgrid_icon.png");
            if let Ok(dyn_img) = image::load_from_memory(ICON_PNG) {
                let rgba = dyn_img.to_rgba8();
                let resized = image::imageops::resize(
                    &rgba,
                    48,
                    48,
                    image::imageops::FilterType::Lanczos3,
                );
                let size = [resized.width() as usize, resized.height() as usize];
                let color_img = egui::ColorImage::from_rgba_unmultiplied(size, resized.as_raw());
                let tex = ctx.load_texture(
                    "anvilgrid_titlebar_icon",
                    color_img,
                    egui::TextureOptions::LINEAR,
                );
                self.app_icon_tex = Some(tex);
            }
        }
        self.app_icon_tex.as_ref().map(|t| t.id())
    }

    /// Seçili aralık için satır bazlı (veya tek sütun seçildiyse alttaki boş hücreye) hücre içi Mini Grafik (Sparkline) ekler.
    pub fn add_sparkline_for_selection(&mut self, kind: anvilgrid_core::SparklineKind) {
        let s_idx = self.wb.active_sheet;
        let (r0, r1, c0, c1) = self.selection.normalized();
        let color = match kind {
            anvilgrid_core::SparklineKind::Line => ColorRgb::new(37, 99, 235),
            anvilgrid_core::SparklineKind::Column => ColorRgb::new(13, 148, 136),
            anvilgrid_core::SparklineKind::WinLoss => ColorRgb::new(22, 163, 74),
        };
        let mut added = 0usize;
        if c1 > c0 {
            // Her satır için sağdaki ilk boş sütuna mini grafik koy
            let target_col = self.find_first_empty_col_right(s_idx, r0, c1 + 1);
            for vr in r0..=r1 {
                let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
                self.wb.sheets[s_idx]
                    .sparklines
                    .retain(|sp| !(sp.target_row == pr && sp.target_col == target_col));
                self.wb.sheets[s_idx].sparklines.push(anvilgrid_core::SparklineSpec {
                    target_row: pr,
                    target_col,
                    src_r0: pr,
                    src_c0: c0,
                    src_r1: pr,
                    src_c1: c1,
                    kind,
                    color,
                });
                added += 1;
            }
        } else if r1 > r0 {
            // Tek sütun: altındaki ilk boş satıra mini grafik koy
            let target_vr = self.find_first_empty_vis_row_below(s_idx, r1 + 1, c0);
            let target_pr = self.wb.sheets[s_idx].visual_to_physical_row(target_vr);
            let pr0 = self.wb.sheets[s_idx].visual_to_physical_row(r0);
            let pr1 = self.wb.sheets[s_idx].visual_to_physical_row(r1);
            self.wb.sheets[s_idx]
                .sparklines
                .retain(|sp| !(sp.target_row == target_pr && sp.target_col == c0));
            self.wb.sheets[s_idx].sparklines.push(anvilgrid_core::SparklineSpec {
                target_row: target_pr,
                target_col: c0,
                src_r0: pr0.min(pr1),
                src_c0: c0,
                src_r1: pr0.max(pr1),
                src_c1: c0,
                kind,
                color,
            });
            added = 1;
        }
        if added > 0 {
            self.wb.dirty = true;
            self.status_message = format!("{} hücre içi mini grafik (Sparkline) eklendi", added);
        } else {
            self.status_message = "Mini grafik için en az 2 sayısal hücre seçin".to_string();
        }
    }

    /// Seçili aralığa tek tıkla Veri Çubuğu / Renk Ölçeği / 3'lü Ok Simge Kümesi ekler.
    pub fn apply_quick_cond_format(&mut self, kind: anvilgrid_core::CondFormatKind) {
        let s_idx = self.wb.active_sheet;
        let (r0, r1, c0, c1) = self.selection.normalized();
        let pr0 = self.wb.sheets[s_idx].visual_to_physical_row(r0);
        let pr1 = self.wb.sheets[s_idx].visual_to_physical_row(r1);
        let rule = anvilgrid_core::CondFormatRule {
            r0: pr0.min(pr1),
            c0,
            r1: pr0.max(pr1),
            c1,
            kind,
            fill_color: None,
            text_color: None,
        };
        let label = rule.summary_label();
        self.wb.sheets[s_idx].cond_formats.push(rule);
        self.wb.dirty = true;
        self.status_message = format!("Koşullu biçimlendirme eklendi: {}", label);
    }

    /// Belirtilen temayı anında uygular ve `settings.json`'a kalıcı olarak yazar.
    pub fn set_theme(&mut self, mode: ThemeMode) {
        self.theme_mode = mode;
        self.settings.theme = mode;
        self.theme_dirty = true;
        crate::persistence::save_settings(&self.settings);
    }

    pub fn toggle_theme(&mut self) {
        let next = if self.theme_mode.is_dark() {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        self.set_theme(next);
    }

    /// Diskten okunan kalıcı ayarları başlangıçta tüm çalışma alanına uygular.
    pub fn apply_settings_from_disk(&mut self, s: crate::persistence::AppSettings) {
        self.settings = s;
        self.theme_mode = self.settings.theme;
        self.theme_dirty = true;
        self.zoom = (self.settings.default_zoom_pct as f32 / 100.0).clamp(0.7, 1.5);
        self.turkish_formulas = self.settings.turkish_formulas;
        self.show_formulas = self.settings.show_formulas;
        self.show_gridlines = self.settings.show_gridlines;
        self.show_headers = self.settings.show_headers;
        self.show_formula_bar = self.settings.show_formula_bar;
        self.highlight_active_crosshair = self.settings.highlight_active_crosshair;
        self.formula_overwrite_guard = self.settings.formula_overwrite_guard;
        self.sync_formula_bar_from_selection();
    }

    /// Ayarlar penceresindeki değişiklikleri canlı duruma yansıtır ve diske kaydeder.
    pub fn apply_and_save_settings(&mut self) {
        if self.theme_mode != self.settings.theme {
            self.theme_mode = self.settings.theme;
            self.theme_dirty = true;
        }
        self.turkish_formulas = self.settings.turkish_formulas;
        self.show_formulas = self.settings.show_formulas;
        self.show_gridlines = self.settings.show_gridlines;
        self.show_headers = self.settings.show_headers;
        self.show_formula_bar = self.settings.show_formula_bar;
        self.highlight_active_crosshair = self.settings.highlight_active_crosshair;
        self.formula_overwrite_guard = self.settings.formula_overwrite_guard;
        self.sync_formula_bar_from_selection();
        crate::persistence::save_settings(&self.settings);
    }

    /// Tüm ayarları MS Excel varsayılanlarına döndürür ve kaydeder.
    pub fn reset_settings_to_default(&mut self) {
        self.settings = crate::settings::default_settings();
        self.zoom = 1.0;
        self.apply_and_save_settings();
        self.status_message = "Tüm ayarlar varsayılana sıfırlandı".to_string();
    }

    /// "Enter tuşuna bastıktan sonra seçimi taşı" ayarına göre imleci hareket ettirir ve görünür alana kaydırır.
    pub fn advance_selection_after_enter(&mut self, vis_rows_total: usize, col_count: usize) {
        let cur = self.selection.anchor;
        let max_r = vis_rows_total.max(1).saturating_sub(1);
        let max_c = col_count.max(1).saturating_sub(1);
        let (nr, nc) = match self.settings.enter_move_dir {
            crate::persistence::EnterMoveDirection::Down => ((cur.row + 1).min(max_r), cur.col),
            crate::persistence::EnterMoveDirection::Right => (cur.row, (cur.col + 1).min(max_c)),
            crate::persistence::EnterMoveDirection::Up => (cur.row.saturating_sub(1), cur.col),
            crate::persistence::EnterMoveDirection::Left => (cur.row, cur.col.saturating_sub(1)),
            crate::persistence::EnterMoveDirection::None => (cur.row, cur.col),
        };
        self.selection.set_single(nr, nc);
        self.sync_formula_bar_from_selection();
        self.ensure_cell_visible(nr, nc);
    }

    /// Çalışma kitabındaki değişiklikleri O(1) izleyen birleşik revizyon anahtarı (AutoRecover için).
    pub fn workbook_change_rev(&self) -> u64 {
        let mut h = self
            .wb
            .undo_stack
            .current_rev()
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ self.wb.formula_version.wrapping_mul(0xBF58_476D_1CE4_E5B9)
            ^ (self.wb.sheets.len() as u64);
        for sh in &self.wb.sheets {
            h = h
                .rotate_left(7)
                ^ sh.data_revision
                ^ sh.layout_revision.rotate_left(13);
        }
        h
    }

    pub fn refresh_ram_usage(&mut self) {
        if let Some(usage) = memory_stats::memory_stats() {
            self.last_ram_mb = usage.physical_mem as f64 / (1024.0 * 1024.0);
        }
        self.last_ram_check = Instant::now();
        let formula_count: usize = self.wb.sheets.iter().map(|s| s.formulas.len()).sum();
        let wb_heap_mb = self.wb.estimated_heap_bytes() as f64 / (1024.0 * 1024.0);
        self.last_est_heap_mb = wb_heap_mb;
        crate::diagnostics::maybe_record_periodic_snapshot(
            self.last_ram_mb,
            wb_heap_mb,
            self.wb.undo_stack.heap_bytes(),
            self.wb.undo_stack.undo_len(),
            formula_count,
            self.image_tex_cache.len(),
        );
    }

    /// Geçici formül/seçim durum mesajlarını (bayat `"Seçili aralık (...)"` dahil) temizler.
    #[inline]
    pub fn clear_stale_formula_status(&mut self) {
        if self.status_message.starts_with("Seçili aralık")
            || self.status_message.starts_with("Toplanacak hücreleri")
        {
            self.status_message = "Hazır".to_string();
        }
    }

    /// Durum çubuğu sol mod rozeti: `"Hazır"`, `"Düzenle"` veya `"Başvuru Seç"`.
    pub fn ui_mode_label(&self) -> &'static str {
        if self.editing || self.formula_bar_focused {
            if self.edit_buffer.trim_start().starts_with('=')
                && (self.formula_picking_drag
                    || self.formula_pick_range.is_some()
                    || crate::formula_ui::formula_can_pick_cell(self, false))
            {
                "Başvuru Seç"
            } else {
                "Düzenle"
            }
        } else {
            "Hazır"
        }
    }

    /// Sağ tık bağlam menüsünü monotonik açılış sayacıyla ve temiz alt menüyle açar.
    pub fn open_context_menu(
        &mut self,
        target: crate::context_menu::ContextMenuTarget,
        pos: egui::Pos2,
        col_unique_preview: Vec<String>,
    ) {
        self.context_menu_open_seq = self.context_menu_open_seq.wrapping_add(1);
        self.context_menu_submenu = None;
        self.context_menu = Some(ContextMenuState {
            target,
            pos,
            search_query: String::new(),
            just_opened: true,
            pick_from_list_open: false,
            col_unique_preview,
            last_mini_rect: None,
            last_menu_rect: None,
        });
    }

    /// Performans önbellekli `CondFormatCache` (yalnızca `data_revision` veya kurallar değiştiğinde yeniden üretilir).
    pub fn get_or_build_cf_cache(
        &mut self,
        s_idx: usize,
    ) -> Option<std::sync::Arc<anvilgrid_core::CondFormatCache>> {
        use std::hash::{Hash, Hasher};
        let sheet = self.wb.sheets.get(s_idx)?;
        if sheet.cond_formats.is_empty() {
            return None;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for r in &sheet.cond_formats {
            r.r0.hash(&mut h);
            r.r1.hash(&mut h);
            r.c0.hash(&mut h);
            r.c1.hash(&mut h);
            std::mem::discriminant(&r.kind).hash(&mut h);
        }
        let key = (s_idx, sheet.data_revision, sheet.cond_formats.len(), h.finish());
        if let Some((ref k, ref arc)) = self.cached_cf {
            if *k == key {
                return Some(std::sync::Arc::clone(arc));
            }
        }
        let built = std::sync::Arc::new(anvilgrid_core::CondFormatCache::build(
            sheet,
            &self.wb.string_pool,
            &self.wb.style_table,
        ));
        self.cached_cf = Some((key, std::sync::Arc::clone(&built)));
        Some(built)
    }

    pub fn sync_formula_bar_from_selection(&mut self) {
        let c = self.selection.anchor;
        let sheet = self.wb.active_sheet();
        let phys_row = sheet.visual_to_physical_row(c.row);
        self.name_box_buffer = format!("{}{}", col_index_to_letters(c.col), phys_row + 1);

        let sid = sheet.get_style_id(phys_row, c.col);
        let style = self.wb.style_table.get(sid);
        if let Some(formula) = sheet.formulas.get(&(phys_row as u32, c.col as u32)) {
            if sheet.protected && style.hidden_formula {
                self.edit_buffer.clear();
            } else {
                self.edit_buffer =
                    anvilgrid_formula::format_formula_for_display(formula, self.turkish_formulas);
            }
        } else {
            let mut buf = String::new();
            sheet.format_cell_into(
                phys_row,
                c.col,
                &self.wb.string_pool,
                &self.wb.style_table,
                &mut buf,
            );
            self.edit_buffer = buf;
        }
        if !self.editing && !self.formula_bar_focused {
            self.clear_stale_formula_status();
        }
        self.stats_dirty = true;
    }

    /// Kullanıcının şu anda `=` ile başlayan canlı bir formül düzenleyip düzenlemediğini döndürür.
    #[inline]
    pub fn editing_formula_mode(&self) -> bool {
        (self.editing || self.formula_bar_focused) && self.edit_buffer.trim_start().starts_with('=')
    }

    /// Aktif hücre/formül düzenlemesini iptal eder; sayfalar arası formül seçimi aktifse kaynak sayfaya döner.
    pub fn cancel_edit(&mut self) {
        self.editing = false;
        self.side_by_side_editing_right = false;
        self.edit_started_by_typing = false;
        self.formula_bar_focused = false;
        self.formula_pick_range = None;
        self.formula_picking_drag = false;
        self.formula_ac_index = 0;
        self.formula_ac_last_prefix.clear();
        self.formula_popup_rect = None;
        if let Some((orig_s, orig_pr, orig_c)) = self.formula_origin.take() {
            if orig_s < self.wb.sheets.len() {
                self.wb.active_sheet = orig_s;
                let vis_r = self.physical_to_visual_row(orig_s, orig_pr);
                self.selection.set_single(vis_r, orig_c);
            }
        }
        if self.last_validation_error {
            self.last_validation_error = false;
            self.status_message = "Hazır".to_string();
        }
        self.clear_stale_formula_status();
        self.sync_formula_bar_from_selection();
    }

    pub fn physical_to_visual_row(&self, sheet_idx: usize, phys_row: usize) -> usize {
        let sheet = &self.wb.sheets[sheet_idx];
        if sheet.filter.has_active_rules() {
            sheet
                .filter
                .visible_rows
                .iter()
                .position(|&r| r as usize == phys_row)
                .unwrap_or(0)
        } else {
            phys_row
        }
    }

    /// Sayfa değiştirir; eğer kullanıcı canlı bir formül (`=...`) düzenliyorsa formülü ONAYLAMADAN
    /// hedef sayfaya geçer ve tıklanan hücrelerin `'Sayfa2'!B3` olarak eklenmesine izin verir!
    pub fn switch_sheet_preserving_formula(&mut self, target_idx: usize) {
        if target_idx >= self.wb.sheets.len() {
            return;
        }
        if self.wb.sheets[target_idx].hidden {
            self.wb.sheets[target_idx].hidden = false;
            self.wb.dirty = true;
        }
        if self.editing_formula_mode() {
            if self.formula_origin.is_none() {
                let from_right = self.side_by_side_enabled
                    && (self.side_by_side_editing_right
                        || (self.side_by_side_active_pane && self.formula_bar_focused));
                let orig_s = if from_right {
                    self.side_by_side_sheet_idx
                        .min(self.wb.sheets.len().saturating_sub(1))
                } else {
                    self.wb.active_sheet
                };
                let orig_c = if from_right {
                    self.side_by_side_selection.anchor
                } else {
                    self.selection.anchor
                };
                let orig_pr = self.wb.sheets[orig_s]
                    .visual_to_physical_row(orig_c.row);
                self.formula_origin = Some((orig_s, orig_pr, orig_c.col));
            }
            self.wb.active_sheet = target_idx;
            self.editing = false;
            self.side_by_side_editing_right = false;
            self.formula_bar_focused = true;
            self.formula_picking_drag = false;
            self.formula_cursor_to_end = true;
            self.scroll_x = 0.0;
            self.scroll_y = 0.0;
            self.stats_dirty = true;
            return;
        }
        self.commit_edit();
        self.side_by_side_active_pane = false;
        self.wb.active_sheet = target_idx;
        self.reset_transient_interaction_state();
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        self.selection = Default::default();
        self.audit_arrows.clear();
        self.cross_sheet_precedents.clear();
        // G15: Sayfa değişince Senaryo Yöneticisi taslak girdilerini sıfırla
        self.scenario_dialog.change_entries.clear();
        self.scenario_dialog.new_name.clear();
        self.scenario_dialog.selected_idx = None;
        self.scenario_dialog.add_cell_ref.clear();
        self.scenario_dialog.add_cell_val.clear();
        self.scenario_dialog.result_cells_input.clear();
        self.scenario_dialog.error_msg.clear();
        self.sync_formula_bar_from_selection();
    }

    /// G08: Düzenlemeyi onaylar; veri doğrulama veya sayfa koruması reddederse `false` döner
    /// ve seçim aynı hücrede kalır (0 satır ilerleme!).
    pub fn commit_edit(&mut self) -> bool {
        if !self.editing && !self.formula_bar_focused {
            self.side_by_side_editing_right = false;
            return true;
        }
        if (self.side_by_side_editing_right
            || (self.side_by_side_active_pane && self.formula_bar_focused))
            && self.side_by_side_enabled
            && !self.side_by_side_in_right_draw
            && self.formula_origin.is_none()
        {
            self.side_by_side_editing_right = false;
            self.side_by_side_in_right_draw = true;
            let saved_sh = self.wb.active_sheet;
            let r_sh = self
                .side_by_side_sheet_idx
                .min(self.wb.sheets.len().saturating_sub(1));
            self.wb.active_sheet = r_sh;
            std::mem::swap(&mut self.selection, &mut self.side_by_side_selection);
            let ok = self.commit_edit();
            if self.side_by_side_active_pane {
                self.sync_formula_bar_from_selection();
            }
            std::mem::swap(&mut self.selection, &mut self.side_by_side_selection);
            self.wb.active_sheet = saved_sh;
            self.side_by_side_in_right_draw = false;
            if !self.side_by_side_active_pane {
                self.sync_formula_bar_from_selection();
            }
            return ok;
        }
        self.side_by_side_editing_right = false;
        let origin = self.formula_origin.take();
        let (s_idx, phys_row, target_col) = if let Some((os, opr, oc)) = origin {
            if os < self.wb.sheets.len() {
                self.wb.active_sheet = os;
                let vis_r = self.physical_to_visual_row(os, opr);
                self.selection.set_single(vis_r, oc);
                (os, opr, oc)
            } else {
                let s_idx = self.wb.active_sheet;
                let c = self.selection.anchor;
                let pr = self.wb.sheets[s_idx].visual_to_physical_row(c.row);
                (s_idx, pr, c.col)
            }
        } else {
            let s_idx = self.wb.active_sheet;
            let c = self.selection.anchor;
            let pr = self.wb.sheets[s_idx].visual_to_physical_row(c.row);
            (s_idx, pr, c.col)
        };
        if self.wb.is_cell_locked(s_idx, phys_row, target_col) {
            self.editing = false;
            self.formula_bar_focused = false;
            self.sync_formula_bar_from_selection();
            self.status_message =
                "Bu hücre korumalı! Düzenlemek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return false;
        }
        crate::diagnostics::set_last_cmd(crate::diagnostics::CmdTag::Edit);
        let text = self.edit_buffer.clone();
        // G08: Veri Doğrulama kontrolü — reddedilirse aynı hücrede kal ve anlaşılır hata göster!
        if let Some(dv) = self.wb.sheets[s_idx].validation_for_cell(phys_row, target_col) {
            if let Err(err_msg) = dv.validate(&text) {
                let cell_lbl = format!("{}{}", col_index_to_letters(target_col), phys_row + 1);
                self.status_message = match &dv.kind {
                    anvilgrid_core::ValidationKind::NumberRange { min, max } => format!(
                        "{} için {} ile {} arasında bir sayı girin. Önceki değer korundu.",
                        cell_lbl,
                        format_tr_validation_bound(*min),
                        format_tr_validation_bound(*max)
                    ),
                    anvilgrid_core::ValidationKind::List(_) => {
                        format!("{} — {}. Önceki değer korundu.", cell_lbl, err_msg)
                    }
                };
                self.last_validation_error = true;
                self.editing = false;
                self.formula_bar_focused = false;
                self.formula_pick_range = None;
                self.formula_picking_drag = false;
                self.formula_popup_rect = None;
                self.sync_formula_bar_from_selection();
                return false;
            }
        }
        if text.trim_start().starts_with('=') {
            let balanced = crate::formula_ui::auto_close_formula_parens(&text);
            let new_canon = anvilgrid_formula::normalize_to_canonical_en(&balanced);
            let existing_f = self.wb.sheets[s_idx]
                .formulas
                .get(&(phys_row as u32, target_col as u32))
                .cloned();
            if existing_f.as_deref() != Some(new_canon.as_str()) {
                let old = if self.wb.sheets[s_idx]
                    .spill_sources
                    .contains_key(&(phys_row as u32, target_col as u32))
                {
                    CellValue::Empty
                } else {
                    self.wb.sheets[s_idx].get_cell(phys_row, target_col, &self.wb.string_pool)
                };
                let sid = self.wb.sheets[s_idx].get_style_id(phys_row, target_col);
                let evaluated = anvilgrid_formula::FormulaEngine::set_formula_cell(
                    &mut self.wb,
                    s_idx,
                    phys_row,
                    target_col,
                    &balanced,
                );
                let new_f = self.wb.sheets[s_idx]
                    .formulas
                    .get(&(phys_row as u32, target_col as u32))
                    .cloned();
                self.wb.undo_stack.push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes: vec![(phys_row, target_col, old, evaluated, sid, sid, existing_f, new_f)],
                });
                self.wb.dirty = true;
            }
        } else {
            // Formül Koruması: mevcut formül hücresinin üzerine düz veri / boş değer yazılıyorsa onay iste!
            if self.formula_overwrite_guard {
                if let Some(existing_f) = self.wb.sheets[s_idx]
                    .formulas
                    .get(&(phys_row as u32, target_col as u32))
                    .cloned()
                {
                    let display_f = anvilgrid_formula::format_formula_for_display(
                        &existing_f,
                        self.turkish_formulas,
                    );
                    self.pending_formula_overwrite = Some(PendingFormulaOverwrite::EditCell {
                        sheet_idx: s_idx,
                        phys_row,
                        col: target_col,
                        existing_formula: display_f,
                        new_text: text,
                    });
                    self.editing = false;
                    self.edit_started_by_typing = false;
                    self.formula_bar_focused = false;
                    self.formula_pick_range = None;
                    self.formula_picking_drag = false;
                    self.formula_popup_rect = None;
                    self.sync_formula_bar_from_selection();
                    self.status_message =
                        "Formül Koruması: Formül hücresini değiştirmek için onay bekleniyor"
                            .to_string();
                    return false;
                }
            }
            let was_spilled = self.wb.sheets[s_idx]
                .spill_sources
                .contains_key(&(phys_row as u32, target_col as u32));
            let old = if was_spilled {
                CellValue::Empty
            } else {
                self.wb.sheets[s_idx].get_cell(phys_row, target_col, &self.wb.string_pool)
            };
            let sid = self.wb.sheets[s_idx].get_style_id(phys_row, target_col);
            let old_f = self.wb.sheets[s_idx]
                .formulas
                .remove(&(phys_row as u32, target_col as u32));
            let had_formula = old_f.is_some();
            let had_spill_anchor = self.wb.sheets[s_idx]
                .spill_ranges
                .contains_key(&(phys_row as u32, target_col as u32))
                || self.wb.sheets[s_idx]
                    .spill_blocked_anchors
                    .contains(&(phys_row as u32, target_col as u32));
            let val = CellValue::parse_user_input(&text);
            let is_multiline = text.contains('\n');
            let new_sid = if is_multiline {
                let mut st = self.wb.style_table.get(sid).clone();
                if !st.wrap_text {
                    st.wrap_text = true;
                    self.wb.style_table.intern(st)
                } else {
                    sid
                }
            } else {
                sid
            };
            if old != val || had_formula || was_spilled || new_sid != sid {
                self.wb.sheets[s_idx].set_cell_raw(
                    phys_row,
                    target_col,
                    val.clone(),
                    &mut self.wb.string_pool,
                );
                if new_sid != sid {
                    self.wb.sheets[s_idx].set_style_id(phys_row, target_col, new_sid);
                }
                if is_multiline {
                    let pool = &self.wb.string_pool;
                    let st = &self.wb.style_table;
                    self.wb.sheets[s_idx].auto_fit_row(phys_row, pool, st);
                }
                self.wb.undo_stack.push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes: vec![(phys_row, target_col, old, val, sid, new_sid, old_f, None)],
                });
                self.wb.dirty = true;
                // Yalnızca formül veya taşma çapası değiştiyse DAG önbelleğini geçersizleştir (skaler veri düzenlemesinde DAG korunur!).
                if had_formula || had_spill_anchor {
                    self.wb.bump_formula_version();
                }
            }
            if self.settings.calc_mode == crate::persistence::CalcMode::Automatic {
                let _ = anvilgrid_formula::FormulaEngine::recalculate_from(
                    &mut self.wb,
                    s_idx,
                    phys_row,
                    target_col,
                );
            } else {
                if self.wb.sheets[s_idx]
                    .spill_ranges
                    .contains_key(&(phys_row as u32, target_col as u32))
                {
                    self.wb.sheets[s_idx].clear_spill_for_anchor(
                        phys_row,
                        target_col,
                        &mut self.wb.string_pool,
                    );
                }
                self.needs_recalc = true;
            }
            if self.wb.sheets[s_idx].filter.has_active_rules() {
                self.wb.recompute_filter(s_idx);
            }
        }
        if self.last_validation_error {
            self.status_message = "Hazır".to_string();
            self.last_validation_error = false;
        }
        self.editing = false;
        self.edit_started_by_typing = false;
        self.formula_bar_focused = false;
        self.formula_pick_range = None;
        self.formula_picking_drag = false;
        self.formula_ac_index = 0;
        self.formula_ac_last_prefix.clear();
        self.formula_popup_rect = None;
        self.clear_stale_formula_status();
        self.last_paste_ctx = None;
        self.smart_paste_menu_open = false;
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        true
    }

    /// Kaydedilmemiş değişiklik varsa onay sorar, yoksa yeni boş kitap açar.
    pub fn request_new_workbook(&mut self) {
        if self.editing || self.formula_bar_focused {
            self.commit_edit();
        }
        if self.wb.has_unsaved_changes() {
            self.pending_dirty_action = PendingDirtyAction::NewWorkbook;
            self.confirm_close_open = true;
        } else {
            self.reset_to_new_workbook();
        }
    }

    /// Formül çubuğundaki metin aktif hücrenin mevcut değerinden gerçekten farklı mı?
    pub fn formula_bar_has_unsaved_text(&self) -> bool {
        let c = self.selection.anchor;
        let sheet = self.wb.active_sheet();
        let phys_row = sheet.visual_to_physical_row(c.row);
        let current = if let Some(formula) = sheet.formulas.get(&(phys_row as u32, c.col as u32)) {
            anvilgrid_formula::format_formula_for_display(formula, self.turkish_formulas)
        } else {
            let mut buf = String::new();
            sheet.format_cell_into(phys_row, c.col, &self.wb.string_pool, &self.wb.style_table, &mut buf);
            buf
        };
        self.edit_buffer != current
    }

    /// Yalnızca diyalog/modal pencereler (yüzen açılır menüler hariç) açıksa `true`.
    pub fn any_dialog_window_open(&self) -> bool {
        self.confirm_close_open
            || self.confirm_delete_filtered_open
            || self.print_dialog.open
            || self.rename_sheet_modal.is_some()
            || self.stats_modal_open
            || self.shortcuts_modal_open
            || self.quick_analysis_open
            || self.update_modal_open
            || self.fx_dialog_open
            || self.find_dialog.open
            || self.cond_fmt_dialog.open
            || self.cf_manager_dialog.open
            || self.formula_eval_dialog.open
            || self.scenario_dialog.open
            || self.data_table_dialog.open
            || self.feedback_dialog.open
            || self.validation_dialog.open
            || self.comment_dialog.open
            || self.sort_dialog.open
            || self.pivot_dialog.open
            || self.chart_dialog.open
            || self.command_palette_open
            || self.name_manager_dialog.open
            || self.row_height_dialog.open
            || self.paste_special_open
            || self.table_format_dialog.open
            || self.hyperlink_dialog.open
            || self.goal_seek_dialog.open
            || self.error_audit_dialog.open
            || self.delete_cells_dialog.open
            || self.insert_cells_dialog.open
            || self.format_cells_dialog.open
            || self.custom_numfmt_dialog.open
            || self.protect_sheet_dialog.open
            || self.autorecover_prompt.is_some()
            || self.settings_open
            || self.text_to_cols_dialog.open
            || self.remove_dups_dialog.open
            || self.col_summary_dialog.open
            || self.subtotal_dialog.open
            || self.sheet_picker_open
            || self.unhide_sheets_modal_open
            || self.large_copy_warning.is_some()
            || self.debit_credit_dialog.open
            || self.vat_tevkifat_dialog.open
            || self.compare_sheets_dialog.open
            || self.pending_formula_overwrite.is_some()
            || self.text_numbers_dialog.open
    }

    /// Herhangi bir modal veya açılır pencere açıksa `true` döndürür (klavye/fare sızıntısını önler).
    pub fn any_modal_open(&self) -> bool {
        self.active_ribbon_popup.is_some()
            || self.filter_popup.is_some()
            || self.context_menu.is_some()
            || self.confirm_close_open
            || self.confirm_delete_filtered_open
            || self.print_dialog.open
            || self.rename_sheet_modal.is_some()
            || self.stats_modal_open
            || self.shortcuts_modal_open
            || self.quick_analysis_open
            || self.update_modal_open
            || self.fx_dialog_open
            || self.find_dialog.open
            || self.cond_fmt_dialog.open
            || self.cf_manager_dialog.open
            || self.formula_eval_dialog.open
            || self.scenario_dialog.open
            || self.data_table_dialog.open
            || self.feedback_dialog.open
            || self.validation_dialog.open
            || self.comment_dialog.open
            || self.sort_dialog.open
            || self.pivot_dialog.open
            || self.chart_dialog.open
            || self.command_palette_open
            || self.name_manager_dialog.open
            || self.row_height_dialog.open
            || self.paste_special_open
            || self.table_format_dialog.open
            || self.hyperlink_dialog.open
            || self.goal_seek_dialog.open
            || self.error_audit_dialog.open
            || self.delete_cells_dialog.open
            || self.insert_cells_dialog.open
            || self.format_cells_dialog.open
            || self.custom_numfmt_dialog.open
            || self.protect_sheet_dialog.open
            || self.autorecover_prompt.is_some()
            || self.settings_open
            || self.text_to_cols_dialog.open
            || self.remove_dups_dialog.open
            || self.col_summary_dialog.open
            || self.subtotal_dialog.open
            || self.sheet_picker_open
            || self.unhide_sheets_modal_open
            || self.large_copy_warning.is_some()
            || self.debit_credit_dialog.open
            || self.vat_tevkifat_dialog.open
            || self.compare_sheets_dialog.open
            || self.pending_formula_overwrite.is_some()
            || self.text_numbers_dialog.open
            || self.smart_paste_menu_open
            || self.bg_progress.is_some()
            || self.charts_window_open
            || self.validation_dropdown_cell.is_some()
    }

    /// Geçici etkileşim/sürükleme/açılır menü durumlarını temizler (sayfa değişimi, yeni kitap, dosya açma).
    pub fn reset_transient_interaction_state(&mut self) {
        self.fill_handle_drag = None;
        self.last_fill_preview_rect = None;
        self.move_cells_drag = None;
        self.resizing_col = None;
        self.resizing_row = None;
        self.pending_col_resize = None;
        self.pending_row_resize = None;
        self.edit_started_by_typing = false;
        self.is_dragging_selection = false;
        self.last_cell_click = None;
        self.is_row_header_drag = false;
        self.is_col_header_drag = false;
        self.is_full_row_selection = false;
        self.is_full_col_selection = false;
        self.is_select_all = false;
        self.selected_extra_rows.clear();
        self.selected_extra_cols.clear();
        self.cached_cf_formula = None;
        self.selected_floating_obj = None;
        self.floating_drag = None;
        self.context_menu = None;
        self.context_menu_submenu = None;
        self.validation_dropdown_cell = None;
        self.filter_popup = None;
        self.formula_picking_drag = false;
        self.formula_pick_range = None;
        self.formula_popup_rect = None;
        self.formula_origin = None;
        self.virtual_row_horizon = crate::grid::BASE_VIRTUAL_ROWS;
        self.virtual_col_horizon = crate::grid::BASE_VIRTUAL_COLS;
        // Yeni/açılan kitapta eski Yazdır filtreleri ve kopya sayıları asla sızmamalı!
        self.print_dialog.page_range_mode = 0;
        self.print_dialog.page_range_text.clear();
        self.print_dialog.copies = 1;
        self.print_dialog.scope_idx = 0;
        self.print_dialog.preview_page = 0;
        self.print_dialog.selected_sheet_flags.clear();
        self.print_dialog.cached_plan_key = 0;
        self.print_dialog.cached_pages.clear();
    }

    /// Formül veya dinamik dizi taşması bulunan herhangi bir sayfa varsa (El İle modda değilse)
    /// DAG önbelleğini geçersizleştirip tüm çalışma kitabını yeniden hesaplar.
    pub fn recalc_if_needed(&mut self) {
        anvilgrid_formula::FormulaEngine::invalidate_cache();
        if self
            .wb
            .sheets
            .iter()
            .any(|s| !s.formulas.is_empty() || !s.spill_ranges.is_empty())
        {
            if self.settings.calc_mode == crate::persistence::CalcMode::Manual {
                self.needs_recalc = true;
                return;
            }
            let t0 = Instant::now();
            crate::diagnostics::set_last_cmd(crate::diagnostics::CmdTag::Recalc);
            let rep = anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
            crate::diagnostics::record_op_timing(
                "recalc",
                t0.elapsed().as_millis(),
                &format!("eval={}", rep.evaluated_cells),
            );
        }
    }

    /// Tüm sıralama arayüzlerinin (`context_menu`, `dialogs`, `filter_popup`, `ribbon`) ortak yolu:
    /// aktif sayfayı sıralar, DAG önbelleğini yeniler ve formülleri/taşmaları yeniden hesaplar.
    /// `> 40.000` satırlı büyük tablolarda (gerçek UI modunda) yüzde ilerlemeli ve güvenli iptal edilebilir
    /// arka plan iş parçacığında çalışır!
    pub fn sort_active_sheet(&mut self, keys: &[(usize, bool)], has_header: Option<bool>) {
        if keys.is_empty() {
            return;
        }
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            self.status_message =
                "Sayfa korumalı! Sıralama yapmak için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        let rows = self.wb.sheets[s_idx].row_count;
        let hdr = has_header.unwrap_or_else(|| {
            self.wb.sheets[s_idx].filter.enabled || self.wb.sheets[s_idx].row_count > 1
        });
        if rows > 40_000 && !cfg!(test) {
            self.start_bg_sort(keys.to_vec(), hdr);
            return;
        }
        let t0 = Instant::now();
        crate::diagnostics::set_last_cmd(crate::diagnostics::CmdTag::Sort);
        if keys.len() == 1 && has_header.is_none() {
            self.wb.sort_sheet(s_idx, keys[0].0, keys[0].1);
        } else {
            self.wb.sort_sheet_multi(s_idx, keys, hdr);
        }
        crate::diagnostics::record_op_timing(
            "sort",
            t0.elapsed().as_millis(),
            &format!("rows={rows}"),
        );
        self.recalc_if_needed();
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
    }

    /// Büyük sıralama işlemini kopya çalışma kitabı üzerinde arka plan iş parçacığında (`%0–%100` + güvenli iptal) başlatır.
    pub fn start_bg_sort(&mut self, keys: Vec<(usize, bool)>, has_header: bool) {
        if self.bg_progress.is_some() || keys.is_empty() {
            return;
        }
        let s_idx = self.wb.active_sheet;
        let snap = self.wb.clone_for_snapshot();
        let tx = self.bg_tx.clone();
        let progress_tenths = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let p_clone = std::sync::Arc::clone(&progress_tenths);
        let c_clone = std::sync::Arc::clone(&cancel_flag);
        let keys_desc = if keys[0].1 {
            "A'dan Z'ye".to_string()
        } else {
            "Z'den A'ya".to_string()
        };
        let auto_calc = self.settings.calc_mode == crate::persistence::CalcMode::Automatic;
        self.bg_progress = Some(ActiveBgProgress {
            title: format!("Tablo Sıralanıyor ({})...", keys_desc),
            progress_tenths,
            cancel_flag,
            started_at: Instant::now(),
        });
        self.busy_label = Some("Tablo sıralanıyor...".to_string());

        std::thread::spawn(move || {
            let t0 = Instant::now();
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let mut wb_work = snap;
                match wb_work.sort_sheet_multi_with_progress(
                    s_idx,
                    &keys,
                    has_header,
                    &p_clone,
                    &c_clone,
                ) {
                    Ok(()) => {
                        if auto_calc && !c_clone.load(std::sync::atomic::Ordering::Relaxed) {
                            let _ = anvilgrid_formula::FormulaEngine::recalculate_all_with_progress(
                                &mut wb_work,
                                &p_clone,
                                &c_clone,
                            );
                        }
                        if c_clone.load(std::sync::atomic::Ordering::Relaxed) {
                            (None, true)
                        } else {
                            (Some(wb_work), false)
                        }
                    }
                    Err(_) => (None, true),
                }
            }));
            let (wb_opt, cancelled) = match outcome {
                Ok(pair) => pair,
                Err(_) => (None, true),
            };
            let _ = tx.send(BgTaskResult::SortComplete {
                wb: wb_opt,
                keys_desc,
                cancelled,
                elapsed_ms: t0.elapsed().as_millis(),
            });
        });
    }

    /// `F9` / `Şimdi Hesapla`: `> 25.000` formülde (gerçek UI modunda) arka plan yüzdelik ilerlemeli
    /// + güvenli iptal edilebilir hesaplama başlatır; küçük/orta kitaplarda anında senkron çalışır.
    pub fn trigger_recalculate_all(&mut self) {
        let total_formulas: usize = self.wb.sheets.iter().map(|s| s.formulas.len()).sum();
        if total_formulas > 25_000 && !cfg!(test) {
            self.start_bg_recalculate_all();
            return;
        }
        let t0 = Instant::now();
        let rep = anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        self.needs_recalc = false;
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.status_message = format!(
            "{} formül yeniden hesaplandı ({} ms){}",
            rep.evaluated_cells,
            t0.elapsed().as_millis(),
            if rep.cycles_detected > 0 {
                format!(" — {} döngüsel başvuru!", rep.cycles_detected)
            } else {
                String::new()
            }
        );
    }

    /// Büyük çalışma kitabı hesaplamasını arka plan iş parçacığında (`%0–%100` + güvenli iptal) başlatır.
    pub fn start_bg_recalculate_all(&mut self) {
        if self.bg_progress.is_some() {
            return;
        }
        let snap = self.wb.clone_for_snapshot();
        let tx = self.bg_tx.clone();
        let progress_tenths = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let p_clone = std::sync::Arc::clone(&progress_tenths);
        let c_clone = std::sync::Arc::clone(&cancel_flag);
        self.bg_progress = Some(ActiveBgProgress {
            title: "Formüller Hesaplanıyor...".to_string(),
            progress_tenths,
            cancel_flag,
            started_at: Instant::now(),
        });
        self.busy_label = Some("Formüller hesaplanıyor...".to_string());

        std::thread::spawn(move || {
            let t0 = Instant::now();
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let mut wb_work = snap;
                match anvilgrid_formula::FormulaEngine::recalculate_all_with_progress(
                    &mut wb_work,
                    &p_clone,
                    &c_clone,
                ) {
                    Ok(rep) => (Some(wb_work), Some(rep), false),
                    Err(_) => (None, None, true),
                }
            }));
            let (wb_opt, rep_opt, cancelled) = match outcome {
                Ok(v) => v,
                Err(_) => (None, None, true),
            };
            let _ = tx.send(BgTaskResult::RecalcComplete {
                wb: wb_opt,
                report: rep_opt,
                cancelled,
                elapsed_ms: t0.elapsed().as_millis(),
            });
        });
    }

    /// Aktif arka plan hesaplama/sıralama işine güvenli iptal sinyali gönderir.
    pub fn cancel_active_bg_job(&mut self) {
        if let Some(ref bg) = self.bg_progress {
            bg.cancel_flag
                .store(true, std::sync::atomic::Ordering::Release);
            self.status_message = "İşlem iptal ediliyor...".to_string();
        }
    }

    /// Geri Al (`Ctrl+Z` ve araç çubuğu düğmesi ortak yolu) — formülleri ve taşmaları da anında yeniden hesaplar!
    pub fn perform_undo(&mut self) -> bool {
        if self.wb.undo() {
            self.last_paste_ctx = None;
            self.smart_paste_menu_open = false;
            self.recalc_if_needed();
            self.sync_formula_bar_from_selection();
            self.refresh_ram_usage();
            self.stats_dirty = true;
            self.status_message = "Son işlem geri alındı".to_string();
            true
        } else {
            false
        }
    }

    /// Çoklu Geri Al (`k` adımı tek seferde geri alır — QAT geçmiş açılır listesi için).
    pub fn perform_undo_steps(&mut self, steps: usize) -> usize {
        if steps == 0 {
            return 0;
        }
        let mut done = 0usize;
        for _ in 0..steps {
            if self.wb.undo() {
                done += 1;
            } else {
                break;
            }
        }
        if done > 0 {
            self.last_paste_ctx = None;
            self.smart_paste_menu_open = false;
            self.recalc_if_needed();
            self.sync_formula_bar_from_selection();
            self.refresh_ram_usage();
            self.stats_dirty = true;
            self.status_message = format!("{} işlem geri alındı", done);
        }
        done
    }

    /// Yinele (`Ctrl+Y` ve araç çubuğu düğmesi ortak yolu) — formülleri ve taşmaları da anında yeniden hesaplar!
    pub fn perform_redo(&mut self) -> bool {
        if self.wb.redo() {
            self.last_paste_ctx = None;
            self.smart_paste_menu_open = false;
            self.recalc_if_needed();
            self.sync_formula_bar_from_selection();
            self.refresh_ram_usage();
            self.stats_dirty = true;
            self.status_message = "İşlem yinelendi".to_string();
            true
        } else {
            false
        }
    }

    /// Çoklu Yinele (`k` adımı tek seferde yineler — QAT geçmiş açılır listesi için).
    pub fn perform_redo_steps(&mut self, steps: usize) -> usize {
        if steps == 0 {
            return 0;
        }
        let mut done = 0usize;
        for _ in 0..steps {
            if self.wb.redo() {
                done += 1;
            } else {
                break;
            }
        }
        if done > 0 {
            self.last_paste_ctx = None;
            self.smart_paste_menu_open = false;
            self.recalc_if_needed();
            self.sync_formula_bar_from_selection();
            self.refresh_ram_usage();
            self.stats_dirty = true;
            self.status_message = format!("{} işlem yinelendi", done);
        }
        done
    }

    /// Sürükle-bırak dosya açma: kaydedilmemiş değişiklik varsa önce onay sorar!
    pub fn request_open_path(&mut self, path: PathBuf) {
        if self.editing || self.formula_bar_focused {
            self.commit_edit();
        }
        if self.wb.has_unsaved_changes() {
            self.pending_dirty_action = PendingDirtyAction::OpenPath(path);
            self.confirm_close_open = true;
        } else {
            self.open_path_async(path);
        }
    }

    pub fn reset_to_new_workbook(&mut self) {
        anvilgrid_formula::FormulaEngine::invalidate_cache();
        self.wb = Workbook::new_empty();
        let target_sheets = self.settings.default_sheet_count.clamp(1, 5);
        for i in 2..=target_sheets {
            let mut sh = anvilgrid_core::Sheet::new(format!("Sayfa{i}"));
            sh.ensure_dimensions(100, 26);
            self.wb.sheets.push(sh);
        }
        self.wb.undo_stack.clear();
        self.wb.mark_clean();
        self.zoom = (self.settings.default_zoom_pct as f32 / 100.0).clamp(0.5, 2.5);
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        self.selection = Selection::default();
        self.internal_clipboard = None;
        self.cut_source_range = None;
        self.audit_arrows.clear();
        self.cross_sheet_precedents.clear();
        // G12: Yeni çalışma kitabında İzleme Penceresini ve bul/değiştir eşleşmelerini temizle
        self.watch_cells.clear();
        self.find_dialog.matches.clear();
        self.find_dialog.current_match = 0;
        self.find_dialog.status.clear();
        self.needs_recalc = false;
        // G15: Senaryo taslaklarını sıfırla
        self.scenario_dialog = Default::default();
        self.floating_chart_layouts.clear();
        self.image_tex_cache.clear();
        self.image_tex_failed.clear();
        self.cached_cf = None;
        self.slicer_unique_cache.clear();
        self.chart_series_cache.clear();
        self.pivot_filter_vals_cache = None;
        self.cached_row_metrics = None;
        self.fonts.clear_cell_used_keys();
        self.active_pivot = None;
        self.pivot_panel_open = false;
        self.reset_transient_interaction_state();
        self.sync_formula_bar_from_selection();
        self.status_message = "Yeni çalışma kitabı oluşturuldu".to_string();
    }

    fn remap_app_sheet_indices_on_insert(&mut self, inserted_idx: usize) {
        if let Some(ref mut ap) = self.active_pivot {
            if ap.spec.source_sheet >= inserted_idx {
                ap.spec.source_sheet += 1;
            }
            if ap.target_sheet >= inserted_idx {
                ap.target_sheet += 1;
            }
        }
        for w in &mut self.watch_cells {
            if w.sheet_idx >= inserted_idx {
                w.sheet_idx += 1;
            }
        }
        if let Some((ref mut s, ..)) = self.cut_source_range {
            if *s >= inserted_idx {
                *s += 1;
            }
        }
        if let Some((ref mut s, ..)) = self.formula_origin {
            if *s >= inserted_idx {
                *s += 1;
            }
        }
        if let Some(ref mut s) = self.last_clicked_sheet_tab {
            if *s >= inserted_idx {
                *s += 1;
            }
        }
        if let Some((ref mut s, _)) = self.rename_sheet_modal {
            if *s >= inserted_idx {
                *s += 1;
            }
        }
        if self.side_by_side_sheet_idx >= inserted_idx {
            self.side_by_side_sheet_idx += 1;
        }
        let old_charts = std::mem::take(&mut self.floating_chart_layouts);
        for ((s, ci), rect) in old_charts {
            let ns = if s >= inserted_idx { s + 1 } else { s };
            self.floating_chart_layouts.insert((ns, ci), rect);
        }
        let old_imgs = std::mem::take(&mut self.image_tex_cache);
        for ((s, ii, blen, h), tex) in old_imgs {
            let ns = if s >= inserted_idx { s + 1 } else { s };
            self.image_tex_cache.insert((ns, ii, blen, h), tex);
        }
        let old_failed = std::mem::take(&mut self.image_tex_failed);
        for (s, ii, blen, h) in old_failed {
            let ns = if s >= inserted_idx { s + 1 } else { s };
            self.image_tex_failed.insert((ns, ii, blen, h));
        }
    }

    fn remap_app_sheet_indices_on_move(&mut self, from: usize, to: usize) {
        if from == to {
            return;
        }
        let map_s = |s: usize| -> usize {
            if s == from {
                to
            } else if from < to && s > from && s <= to {
                s - 1
            } else if to < from && s >= to && s < from {
                s + 1
            } else {
                s
            }
        };
        if let Some(ref mut ap) = self.active_pivot {
            ap.spec.source_sheet = map_s(ap.spec.source_sheet);
            ap.target_sheet = map_s(ap.target_sheet);
        }
        for w in &mut self.watch_cells {
            w.sheet_idx = map_s(w.sheet_idx);
        }
        if let Some((ref mut s, ..)) = self.cut_source_range {
            *s = map_s(*s);
        }
        if let Some((ref mut s, ..)) = self.formula_origin {
            *s = map_s(*s);
        }
        if let Some(ref mut s) = self.last_clicked_sheet_tab {
            *s = map_s(*s);
        }
        if let Some((ref mut s, _)) = self.rename_sheet_modal {
            *s = map_s(*s);
        }
        self.side_by_side_sheet_idx = map_s(self.side_by_side_sheet_idx);
        let old_charts = std::mem::take(&mut self.floating_chart_layouts);
        for ((s, ci), rect) in old_charts {
            self.floating_chart_layouts.insert((map_s(s), ci), rect);
        }
        let old_imgs = std::mem::take(&mut self.image_tex_cache);
        for ((s, ii, blen, h), tex) in old_imgs {
            self.image_tex_cache.insert((map_s(s), ii, blen, h), tex);
        }
        let old_failed = std::mem::take(&mut self.image_tex_failed);
        for (s, ii, blen, h) in old_failed {
            self.image_tex_failed.insert((map_s(s), ii, blen, h));
        }
        self.chart_series_cache.clear();
    }

    fn remap_app_sheet_indices_on_delete(&mut self, deleted_idx: usize) {
        self.chart_series_cache.clear();
        let mut drop_pivot = false;
        if let Some(ref mut ap) = self.active_pivot {
            if ap.spec.source_sheet == deleted_idx || ap.target_sheet == deleted_idx {
                drop_pivot = true;
            } else {
                if ap.spec.source_sheet > deleted_idx {
                    ap.spec.source_sheet -= 1;
                }
                if ap.target_sheet > deleted_idx {
                    ap.target_sheet -= 1;
                }
            }
        }
        if drop_pivot {
            self.active_pivot = None;
            self.pivot_panel_open = false;
        }
        self.watch_cells.retain_mut(|w| {
            if w.sheet_idx == deleted_idx {
                false
            } else {
                if w.sheet_idx > deleted_idx {
                    w.sheet_idx -= 1;
                }
                true
            }
        });
        if let Some((s, ..)) = self.cut_source_range {
            if s == deleted_idx {
                self.cut_source_range = None;
            } else if s > deleted_idx {
                if let Some((ref mut cs, ..)) = self.cut_source_range {
                    *cs -= 1;
                }
            }
        }
        if self.wb.sheets.len() < 2 || self.wb.visible_sheet_count() < 2 {
            self.side_by_side_enabled = false;
            self.side_by_side_sheet_idx = 0;
            self.side_by_side_active_pane = false;
            self.side_by_side_editing_right = false;
        } else if self.side_by_side_sheet_idx == deleted_idx {
            self.side_by_side_sheet_idx = (0..self.wb.sheets.len())
                .find(|&i| i != self.wb.active_sheet && !self.wb.sheets[i].hidden)
                .unwrap_or(0);
            self.side_by_side_selection = Selection::default();
            self.side_by_side_editing_right = false;
        } else if self.side_by_side_sheet_idx > deleted_idx {
            self.side_by_side_sheet_idx -= 1;
        }
        if let Some((s, ..)) = self.formula_origin {
            if s == deleted_idx {
                self.formula_origin = None;
            } else if s > deleted_idx {
                if let Some((ref mut fs, ..)) = self.formula_origin {
                    *fs -= 1;
                }
            }
        }
        if let Some(s) = self.last_clicked_sheet_tab {
            if s == deleted_idx {
                self.last_clicked_sheet_tab = None;
            } else if s > deleted_idx {
                self.last_clicked_sheet_tab = Some(s - 1);
            }
        }
        if let Some((s, _)) = self.rename_sheet_modal {
            if s == deleted_idx {
                self.rename_sheet_modal = None;
            } else if s > deleted_idx {
                if let Some((ref mut rs, _)) = self.rename_sheet_modal {
                    *rs -= 1;
                }
            }
        }
        let old_charts = std::mem::take(&mut self.floating_chart_layouts);
        for ((s, ci), rect) in old_charts {
            if s != deleted_idx {
                let ns = if s > deleted_idx { s - 1 } else { s };
                self.floating_chart_layouts.insert((ns, ci), rect);
            }
        }
        let old_imgs = std::mem::take(&mut self.image_tex_cache);
        for ((s, ii, blen, h), tex) in old_imgs {
            if s != deleted_idx {
                let ns = if s > deleted_idx { s - 1 } else { s };
                self.image_tex_cache.insert((ns, ii, blen, h), tex);
            }
        }
        let old_failed = std::mem::take(&mut self.image_tex_failed);
        for (s, ii, blen, h) in old_failed {
            if s != deleted_idx {
                let ns = if s > deleted_idx { s - 1 } else { s };
                self.image_tex_failed.insert((ns, ii, blen, h));
            }
        }
    }

    /// Sayfayı çoğaltır, `AppState` içindeki tüm sayfa indekslerini günceller ve DAG önbelleğini yeniler.
    pub fn duplicate_sheet(&mut self, idx: usize) -> Option<usize> {
        let new_idx = self.wb.duplicate_sheet(idx)?;
        self.remap_app_sheet_indices_on_insert(new_idx);
        anvilgrid_formula::FormulaEngine::invalidate_cache();
        self.recalc_if_needed();
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        Some(new_idx)
    }

    /// Sayfayı sola (`delta = -1`) veya sağa (`delta = 1`) taşır, `AppState` sayfa indekslerini günceller ve DAG'ı yeniler.
    pub fn move_sheet(&mut self, idx: usize, delta: isize) -> Option<usize> {
        let dest = self.wb.move_sheet(idx, delta)?;
        self.remap_app_sheet_indices_on_move(idx, dest);
        anvilgrid_formula::FormulaEngine::invalidate_cache();
        self.recalc_if_needed();
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        Some(dest)
    }

    /// Sayfayı siler, kalan sayfalardaki formül/CF/tanımlı ad başvurularını `#REF!` yapar,
    /// `AppState` sayfa indekslerini günceller ve DAG önbelleğini yeniler.
    pub fn delete_sheet(&mut self, idx: usize) -> bool {
        if self.wb.sheets.len() <= 1 || idx >= self.wb.sheets.len() {
            return false;
        }
        if !self.wb.sheets[idx].hidden && self.wb.visible_sheet_count() <= 1 {
            return false;
        }
        let deleted_name = self.wb.sheets[idx].name.clone();
        if !self.wb.delete_sheet(idx) {
            return false;
        }
        anvilgrid_formula::rewrite_formulas_on_sheet_delete(&mut self.wb, &deleted_name);
        self.remap_app_sheet_indices_on_delete(idx);
        self.selection = Selection::default();
        anvilgrid_formula::FormulaEngine::invalidate_cache();
        self.recalc_if_needed();
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        true
    }

    /// G04: Sayfayı yeniden adlandırır, tüm sayfalardaki formülleri, CF kurallarını, dahili köprüleri ve
    /// tanımlı adları günceller, DAG'ı yeniler ve tek adımda geri alınabilir (`Ctrl+Z`) olarak hesaplar.
    pub fn rename_sheet(&mut self, idx: usize, new_name_raw: &str) -> Result<(), String> {
        let new_name = new_name_raw.trim().to_string();
        if new_name.is_empty() {
            return Err("Sayfa adı boş olamaz".to_string());
        }
        if new_name.chars().count() > 31 {
            return Err("Sayfa adı en fazla 31 karakter olabilir".to_string());
        }
        if let Some(bad) = new_name
            .chars()
            .find(|c| matches!(c, '\\' | '/' | '?' | '*' | '[' | ']' | ':'))
        {
            return Err(format!(
                "Sayfa adı '{}' karakterini içeremez (\\ / ? * [ ] : yasaktır)",
                bad
            ));
        }
        if new_name.starts_with('\'') || new_name.ends_with('\'') {
            return Err("Sayfa adı tek tırnak (') ile başlayamaz veya bitemez".to_string());
        }
        if idx >= self.wb.sheets.len() {
            return Err("Geçersiz sayfa".to_string());
        }
        let old_name = self.wb.sheets[idx].name.clone();
        if old_name == new_name {
            return Ok(());
        }
        if self.wb.sheets.iter().enumerate().any(|(i, s)| {
            i != idx && anvilgrid_formula::eq_sheet_name_tr_shift(&s.name, &new_name)
        }) {
            return Err(format!("'{}' adında başka bir sayfa zaten var", new_name));
        }
        let prev_all_formulas = self.wb.snapshot_all_formulas();
        let prev_defined_names = self.wb.defined_names.clone();
        let prev_all_cond_formats = self.wb.snapshot_all_cond_formats();
        let prev_all_hyperlinks = self.wb.snapshot_all_hyperlinks();

        self.wb.sheets[idx].name = new_name.clone();
        anvilgrid_formula::rewrite_formulas_on_sheet_rename(&mut self.wb, &old_name, &new_name);

        let after_all_formulas = self.wb.snapshot_all_formulas();
        let after_defined_names = self.wb.defined_names.clone();
        let after_all_cond_formats = self.wb.snapshot_all_cond_formats();
        let after_all_hyperlinks = self.wb.snapshot_all_hyperlinks();

        self.wb.undo_stack.push(anvilgrid_core::UndoAction::RenameSheet {
            sheet_idx: idx,
            old_name: old_name.clone(),
            new_name: new_name.clone(),
            prev_all_formulas,
            after_all_formulas,
            prev_defined_names,
            after_defined_names,
            prev_all_cond_formats,
            after_all_cond_formats,
            prev_all_hyperlinks,
            after_all_hyperlinks,
        });
        self.wb.dirty = true;
        anvilgrid_formula::FormulaEngine::invalidate_cache();
        if self.wb.sheets.iter().any(|s| !s.formulas.is_empty()) {
            anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        }
        self.sync_formula_bar_from_selection();
        self.status_message = format!("Sayfa yeniden adlandırıldı: '{}' → '{}'", old_name, new_name);
        Ok(())
    }

    /// G21: Hem yatay hem dikey kaydırma yaparak hedef hücreyi görünür alana getirir
    /// (özel satır yükseklikleri ve gizli satırları dikkate alır!).
    pub fn ensure_cell_visible(&mut self, vis_row: usize, col: usize) {
        let s_idx = self.wb.active_sheet;
        let sheet = &self.wb.sheets[s_idx];
        let zoom = self.zoom;
        let default_row_h = (anvilgrid_core::DEFAULT_ROW_HEIGHT * zoom).round().max(1.0) as f64;
        let freeze_r = sheet.freeze_rows;
        let freeze_c = sheet.freeze_cols;
        if vis_row >= freeze_r {
            let target_y = if !sheet.filter.has_active_rules() {
                let mut y = (vis_row.saturating_sub(freeze_r) as f64) * default_row_h;
                for (&pr_u32, &h) in &sheet.row_heights {
                    let pr = pr_u32 as usize;
                    if pr >= freeze_r && pr < vis_row && !sheet.is_row_hidden(pr) {
                        let rh = (h * zoom).round().max(1.0) as f64;
                        y += rh - default_row_h;
                    }
                }
                for &hr_u32 in &sheet.hidden_rows {
                    let hr = hr_u32 as usize;
                    if hr >= freeze_r && hr < vis_row {
                        y -= default_row_h;
                    }
                }
                y.max(0.0)
            } else {
                let mut y = 0.0_f64;
                for vr in freeze_r..vis_row {
                    let pr = sheet.visual_to_physical_row(vr);
                    if !sheet.is_row_hidden(pr) {
                        y += (sheet.row_height(pr) * zoom).round().max(1.0) as f64;
                    }
                }
                y
            };
            let pr_cur = sheet.visual_to_physical_row(vis_row);
            let cur_row_h = (sheet.row_height(pr_cur) * zoom).round().max(1.0) as f64;
            let view_h = self
                .last_cells_rect
                .map(|r| r.height() as f64)
                .unwrap_or(420.0);
            if target_y < self.scroll_y || target_y + cur_row_h > self.scroll_y + view_h {
                self.scroll_y = (target_y - view_h * 0.25).max(0.0);
            }
        }
        if col >= freeze_c {
            let target_x = crate::grid::col_scroll_x_offset(sheet, freeze_c, col, zoom);
            let col_w = (sheet.col_width(col) * zoom).round() as f64;
            let view_w = self
                .last_cells_rect
                .map(|r| r.width() as f64)
                .unwrap_or(720.0);
            if target_x < self.scroll_x || target_x + col_w > self.scroll_x + view_w {
                self.scroll_x = (target_x - view_w * 0.25).max(0.0);
            }
        }
    }

    /// G12: Satır eklenince izlenen hücre koordinatlarını kaydırır (etiketleri korur).
    pub fn shift_watch_cells_on_rows_inserted(&mut self, sheet_idx: usize, at_row: usize, count: usize) {
        for entry in &mut self.watch_cells {
            if entry.sheet_idx == sheet_idx && (entry.row as usize) >= at_row {
                entry.row = (entry.row as usize + count) as u32;
            }
        }
    }

    /// G12: Satır silinince izlenen hücre koordinatlarını kaydırır (silinen satırdakileri çıkarır).
    pub fn shift_watch_cells_on_rows_deleted(&mut self, sheet_idx: usize, deleted_sorted: &[u32]) {
        if deleted_sorted.is_empty() {
            return;
        }
        self.watch_cells.retain_mut(|entry| {
            if entry.sheet_idx != sheet_idx {
                return true;
            }
            if deleted_sorted.binary_search(&entry.row).is_ok() {
                return false;
            }
            let before = deleted_sorted.partition_point(|&d| d < entry.row);
            entry.row = entry.row.saturating_sub(before as u32);
            true
        });
    }

    /// G12: Sütun eklenince izlenen hücre koordinatlarını kaydırır (etiketleri korur).
    pub fn shift_watch_cells_on_cols_inserted(&mut self, sheet_idx: usize, at_col: usize, count: usize) {
        for entry in &mut self.watch_cells {
            if entry.sheet_idx == sheet_idx && (entry.col as usize) >= at_col {
                entry.col = (entry.col as usize + count) as u32;
            }
        }
    }

    /// G12: Sütun silinince izlenen hücre koordinatlarını kaydırır (silinen sütundakileri çıkarır).
    pub fn shift_watch_cells_on_cols_deleted(&mut self, sheet_idx: usize, at_col: usize, count: usize) {
        if count == 0 {
            return;
        }
        let end_del = at_col + count - 1;
        self.watch_cells.retain_mut(|entry| {
            if entry.sheet_idx != sheet_idx {
                return true;
            }
            let cu = entry.col as usize;
            if cu >= at_col && cu <= end_del {
                return false;
            }
            if cu > end_del {
                entry.col = (cu - count) as u32;
            }
            true
        });
    }

    /// G07: Hedef Ara çözümünü tek bir adanmış Undo kaydıyla uygular (sayfa koruması + aktif filtre uyumlu).
    pub fn apply_goal_seek_solution_with_undo(
        &mut self,
        sheet_idx: usize,
        change_r: usize,
        change_c: usize,
        old_val: CellValue,
        solution: f64,
    ) -> bool {
        if sheet_idx >= self.wb.sheets.len() {
            return false;
        }
        if self.wb.is_cell_locked(sheet_idx, change_r, change_c) {
            self.status_message =
                "Değiştirilecek hücre korumalı! Hedef Ara için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return false;
        }
        let old_style = self.wb.sheets[sheet_idx].get_style_id(change_r, change_c);
        let new_val = if (solution - solution.round()).abs() < 1e-9 && solution.abs() < 1e15 {
            CellValue::Int(solution.round() as i64)
        } else {
            CellValue::Float(solution)
        };
        self.wb.sheets[sheet_idx].set_cell_raw(
            change_r,
            change_c,
            new_val.clone(),
            &mut self.wb.string_pool,
        );
        self.wb.undo_stack.push(anvilgrid_core::UndoAction::SetCell {
            sheet_idx,
            row: change_r,
            col: change_c,
            old_val,
            new_val,
            old_style,
            new_style: old_style,
        });
        self.wb.undo_stack.set_last_label("Hedef Ara");
        self.wb.dirty = true;
        self.wb.bump_formula_version();
        anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        if self.wb.sheets[sheet_idx].filter.has_active_rules() {
            self.wb.recompute_filter(sheet_idx);
        }
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        true
    }

    /// G17 & G18: Yinelenenleri kaldırır (sayfa korumalıysa reddeder, tamamen boş satırları atlar),
    /// hayatta kalan formülleri yeni satır konumlarına eşler ve anında yeniden hesaplar.
    pub fn execute_remove_duplicates(
        &mut self,
        sheet_idx: usize,
        cols: &[usize],
        has_header: bool,
    ) -> (usize, usize, usize) {
        if sheet_idx >= self.wb.sheets.len() {
            return (0, 0, 0);
        }
        if self.wb.sheets[sheet_idx].protected {
            self.status_message =
                "Sayfa korumalı! Yinelenenleri kaldırmak için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return (0, 0, 0);
        }
        let (total_non_empty, removed, kept, mut deleted_rows) =
            self.wb.remove_duplicates_detailed(sheet_idx, cols, has_header);
        if removed > 0 && !deleted_rows.is_empty() {
            deleted_rows.sort_unstable();
            anvilgrid_formula::rewrite_workbook_formulas_on_rows_deleted(
                &mut self.wb,
                sheet_idx,
                &deleted_rows,
            );
            let after_f: Vec<((u32, u32), String)> = self.wb.sheets[sheet_idx]
                .formulas
                .iter()
                .map(|(&k, v)| (k, v.clone()))
                .collect();
            self.wb.undo_stack.set_last_after_formulas(after_f);
            let after_all = self.wb.snapshot_all_formulas();
            let after_dn = self.wb.defined_names.clone();
            self.wb
                .undo_stack
                .set_last_after_all_formulas(after_all, after_dn);
            self.shift_watch_cells_on_rows_deleted(sheet_idx, &deleted_rows);
            anvilgrid_formula::FormulaEngine::invalidate_cache();
            if self.wb.sheets.iter().any(|s| !s.formulas.is_empty()) {
                anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
            }
            if self.wb.sheets[sheet_idx].filter.has_active_rules() {
                self.wb.recompute_filter(sheet_idx);
            }
            self.stats_dirty = true;
        }
        self.sync_formula_bar_from_selection();
        self.refresh_ram_usage();
        self.status_message = format!(
            "{} dolu kayıttan {} tekrar kaldırıldı. {} kayıt kaldı.",
            total_non_empty, removed, kept
        );
        (total_non_empty, removed, kept)
    }

    /// Metni Sütunlara Dönüştür: sayfa koruması denetimli, tek adımda `Ctrl+Z` / `Ctrl+Y` geri alınabilir
    /// ve eklenen sütunlara göre tüm çalışma kitabı formüllerini otomatik kaydırarak yeniden hesaplar!
    pub fn execute_text_to_columns(
        &mut self,
        sheet_idx: usize,
        col: usize,
        delimiter: &str,
        has_header: bool,
    ) -> Result<usize, String> {
        if sheet_idx >= self.wb.sheets.len() {
            return Err("Geçersiz sayfa indeksi.".to_string());
        }
        if self.wb.sheets[sheet_idx].protected {
            return Err(
                "Sayfa korumalı! Metni Sütunlara Dönüştürmek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string(),
            );
        }
        if delimiter.is_empty() {
            return Err("Ayırıcı karakter boş olamaz.".to_string());
        }
        let prev_sheet = Box::new(self.wb.sheets[sheet_idx].clone());
        let prev_all_formulas = self.wb.snapshot_all_formulas();
        let prev_defined_names = self.wb.defined_names.clone();

        let added = self
            .wb
            .split_column_by_delimiter(sheet_idx, col, delimiter, has_header);
        if added > 0 {
            anvilgrid_formula::rewrite_workbook_formulas_on_cols_inserted(
                &mut self.wb,
                sheet_idx,
                col + 1,
                added,
            );
            self.wb.bump_formula_version();
            self.recalc_if_needed();
            if self.wb.sheets[sheet_idx].filter.has_active_rules() {
                self.wb.recompute_filter(sheet_idx);
            }
            let after_sheet = Box::new(self.wb.sheets[sheet_idx].clone());
            let after_all_formulas = self.wb.snapshot_all_formulas();
            let after_defined_names = self.wb.defined_names.clone();
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::ReplaceSheetSnapshot {
                    sheet_idx,
                    prev_sheet,
                    after_sheet,
                    prev_all_formulas,
                    after_all_formulas,
                    prev_defined_names,
                    after_defined_names,
                });
            self.wb.undo_stack.set_last_label("Metni Sütunlara Dönüştür");
            self.wb.dirty = true;
            self.stats_dirty = true;
        }
        self.sync_formula_bar_from_selection();
        Ok(added)
    }

    /// Kaydedilmemiş değişiklik varsa onay sorar, yoksa dosya açma diyaloğunu başlatır.
    pub fn request_open_file_dialog(&mut self) {
        if self.editing || self.formula_bar_focused {
            self.commit_edit();
        }
        if self.wb.has_unsaved_changes() {
            self.pending_dirty_action = PendingDirtyAction::OpenFile;
            self.confirm_close_open = true;
        } else {
            self.start_open_file_dialog();
        }
    }

    /// Seçili hücreleri birleştirir ve ortalar veya mevcut birleşimi çözer (`Ctrl+Z` / `Ctrl+Y` destekli).
    pub fn toggle_merge_selection(&mut self) {
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            self.status_message =
                "Sayfa korumalı! Hücre birleştirmek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        let (r0, r1, c0, c1) = self.selection.normalized();
        let span_cells = (r1.saturating_sub(r0) + 1).saturating_mul(c1.saturating_sub(c0) + 1);
        if self.is_select_all || span_cells > 50_000 {
            self.status_message =
                "Çok büyük alan (50.000+ hücre) tek hücre olarak birleştirilemez.".to_string();
            return;
        }
        let pr0 = self.wb.sheets[s_idx].visual_to_physical_row(r0);
        let pr1 = self.wb.sheets[s_idx].visual_to_physical_row(r1);
        let old_ranges = self.wb.sheets[s_idx].merged_ranges.clone();
        let merged = self.wb.sheets[s_idx].toggle_merge(pr0, c0, pr1, c1);
        let new_ranges = self.wb.sheets[s_idx].merged_ranges.clone();
        if merged {
            self.wb.sheets[s_idx].ensure_dimensions(pr0 + 1, c0 + 1);
            self.wb.apply_style_to_range(s_idx, pr0, pr0, c0, c0, |st| {
                st.h_align = anvilgrid_core::HAlign::Center;
            });
            self.wb.undo_stack.push(anvilgrid_core::UndoAction::SetMergedRanges {
                sheet_idx: s_idx,
                old_ranges,
                new_ranges,
            });
            self.wb.dirty = true;
            self.status_message = format!(
                "Hücreler birleştirildi ({}{}:{}{})",
                col_index_to_letters(c0),
                pr0 + 1,
                col_index_to_letters(c1),
                pr1 + 1
            );
        } else if new_ranges != old_ranges {
            self.wb.undo_stack.push(anvilgrid_core::UndoAction::SetMergedRanges {
                sheet_idx: s_idx,
                old_ranges,
                new_ranges,
            });
            self.wb.dirty = true;
            self.status_message = "Hücre birleştirmesi çözüldü".to_string();
        } else {
            self.status_message = "Birleştirmek için birden fazla hücre seçin".to_string();
        }
    }

    /// Belirtilen sütun indeksinin mevcut seçimde (veya `Ctrl+Tık` ek sütunlarında) olup olmadığını döndürür.
    pub fn is_col_selected(&self, col: usize) -> bool {
        let (_, _, c0, c1) = self.selection.normalized();
        (col >= c0 && col <= c1) || self.selected_extra_cols.contains(&col)
    }

    /// Seçili tüm sütun indekslerini sıralı ve tekil olarak döndürür.
    pub fn selected_cols(&self) -> Vec<usize> {
        let (_, _, c0, c1) = self.selection.normalized();
        let mut set = std::collections::BTreeSet::new();
        for c in c0..=c1 {
            set.insert(c);
        }
        for &c in &self.selected_extra_cols {
            set.insert(c);
        }
        set.into_iter().collect()
    }

    /// MS Excel `Ctrl+X`: seçili aralığı panoya kopyalar ve kesikli çerçeveyle "Taşımaya Hazır" işaretler.
    /// Yapıştır (`Ctrl+V`) çağrılınca kaynak hücreler temizlenerek hedefe atomik taşınır.
    pub fn cut_selection_to_clipboard(&mut self) {
        let (r0, r1, c0, c1) = self.selection.normalized();
        let s_idx = self.wb.active_sheet;
        let anchor_pr = self.wb.sheets[s_idx].visual_to_physical_row(r0);
        if self.wb.is_cell_locked(s_idx, anchor_pr, c0) {
            self.status_message =
                "Sayfa korumalı! Kesmek için Gözden Geçir → Korumayı Kaldır kullanın.".to_string();
            return;
        }
        self.copy_selection_to_clipboard();
        self.cut_source_range = Some((s_idx, r0, r1, c0, c1));
        self.status_message = format!(
            "Kesildi ({}{}:{}{}) — Hedef hücreyi seçip Ctrl+V ile taşıyın (Esc iptal)",
            col_index_to_letters(c0),
            r0 + 1,
            col_index_to_letters(c1),
            r1 + 1
        );
    }

    /// Seçili hücre bloğunu (`src = (sr0, sr1, sc0, sc1)`) yeni hedef köşeye (`dst_r0, dst_c0`)
    /// değer + stil + formülleriyle birlikte tek bir `Ctrl+Z` kaydıyla taşır (sürükle-bırak & `Ctrl+X`).
    pub fn move_cell_block(
        &mut self,
        src: (usize, usize, usize, usize),
        dst_r0: usize,
        dst_c0: usize,
    ) {
        let (sr0, sr1, sc0, sc1) = src;
        if sr0 == dst_r0 && sc0 == dst_c0 {
            return;
        }
        let s_idx = self.wb.active_sheet;
        let rows = sr1 - sr0 + 1;
        let cols = sc1 - sc0 + 1;
        if rows * cols > 100_000 {
            return;
        }
        let anchor_pr = self.wb.sheets[s_idx].visual_to_physical_row(dst_r0);
        if self.wb.is_cell_locked(s_idx, anchor_pr, dst_c0) {
            self.status_message = "Sayfa korumalı! Hücre taşınamadı.".to_string();
            return;
        }

        // 1. Önce kaynak bloğun tam anlık görüntüsünü al ve TÜM kaynak/hedef hücrelerin kilit durumunu doğrula
        let prev_all_formulas = self.wb.snapshot_all_formulas();
        let prev_defined_names = self.wb.defined_names.clone();
        let mut src_phys_coords: Vec<(usize, usize)> = Vec::with_capacity(rows * cols);
        let mut src_snap: Vec<(CellValue, anvilgrid_core::StyleId, Option<String>)> =
            Vec::with_capacity(rows * cols);
        for dr in 0..rows {
            let spr = self.wb.sheets[s_idx].visual_to_physical_row(sr0 + dr);
            for dc in 0..cols {
                let sc = sc0 + dc;
                if self.wb.is_cell_locked(s_idx, spr, sc) {
                    self.status_message = "Sayfa korumalı! Kilitli hücre taşınamadı.".to_string();
                    return;
                }
                src_phys_coords.push((spr, sc));
                let val = self.wb.sheets[s_idx].get_cell(spr, sc, &self.wb.string_pool);
                let sid = self.wb.sheets[s_idx].get_style_id(spr, sc);
                let f = self.wb.sheets[s_idx].formulas.get(&(spr as u32, sc as u32)).cloned();
                src_snap.push((val, sid, f));
            }
        }

        // 2. Etkilenecek tüm benzersiz fiziksel hücrelerin eski durumlarını kaydet (Undo için)
        let mut dst_phys_coords: Vec<(usize, usize)> = Vec::with_capacity(rows * cols);
        for dr in 0..rows {
            let dpr = self.wb.sheets[s_idx].visual_to_physical_row(dst_r0 + dr);
            for dc in 0..cols {
                if self.wb.is_cell_locked(s_idx, dpr, dst_c0 + dc) {
                    self.status_message = "Sayfa korumalı! Hedef hücre kilitli.".to_string();
                    return;
                }
                dst_phys_coords.push((dpr, dst_c0 + dc));
            }
        }
        let mut before_map: std::collections::BTreeMap<
            (usize, usize),
            (CellValue, anvilgrid_core::StyleId),
        > = std::collections::BTreeMap::new();
        for &(r, c) in src_phys_coords.iter().chain(dst_phys_coords.iter()) {
            before_map.entry((r, c)).or_insert_with(|| {
                (
                    self.wb.sheets[s_idx].get_cell(r, c, &self.wb.string_pool),
                    self.wb.sheets[s_idx].get_style_id(r, c),
                )
            });
        }

        // 3. Kaynağı temizle (varsa eski taşmaları da boşalt), sonra hedefe yaz
        for &(spr, sc) in &src_phys_coords {
            self.wb.sheets[s_idx].clear_spill_for_anchor(spr, sc, &mut self.wb.string_pool);
            self.wb.sheets[s_idx].set_cell_raw(spr, sc, CellValue::Empty, &mut self.wb.string_pool);
            self.wb.sheets[s_idx].set_style_id(spr, sc, 0);
            self.wb.sheets[s_idx].formulas.remove(&(spr as u32, sc as u32));
        }
        for (idx, &(dpr, dc)) in dst_phys_coords.iter().enumerate() {
            let (val, sid, f) = &src_snap[idx];
            self.wb.sheets[s_idx].clear_spill_for_anchor(dpr, dc, &mut self.wb.string_pool);
            self.wb.sheets[s_idx].set_cell_raw(dpr, dc, val.clone(), &mut self.wb.string_pool);
            self.wb.sheets[s_idx].set_style_id(dpr, dc, *sid);
            if let Some(formula) = f {
                self.wb.sheets[s_idx].formulas.insert((dpr as u32, dc as u32), formula.clone());
            } else {
                self.wb.sheets[s_idx].formulas.remove(&(dpr as u32, dc as u32));
            }
        }

        // G10 / G06: Bağımlı tüm formülleri tam birebir taşınan fiziksel hücre eşlemesine göre yönlendir!
        // (Aktif filtre altında gizli satırlara dokunan formüller asla yanlış yönlendirilmez.)
        let moved_pairs: Vec<((usize, usize), (usize, usize))> = src_phys_coords
            .iter()
            .copied()
            .zip(dst_phys_coords.iter().copied())
            .collect();
        anvilgrid_formula::redirect_formulas_on_cell_map(&mut self.wb, s_idx, s_idx, &moved_pairs);

        let after_all_formulas = self.wb.snapshot_all_formulas();
        let after_defined_names = self.wb.defined_names.clone();

        // 4. Tek atomik Undo kaydı oluştur (kaynak + hedef + yönlendirilmiş tüm formüller!)
        let mut cell_changes = Vec::with_capacity(before_map.len());
        for ((r, c), (old_val, old_sid)) in before_map {
            let new_val = self.wb.sheets[s_idx].get_cell(r, c, &self.wb.string_pool);
            let new_sid = self.wb.sheets[s_idx].get_style_id(r, c);
            cell_changes.push((s_idx, r, c, old_val, new_val, old_sid, new_sid));
        }
        self.wb
            .undo_stack
            .push(anvilgrid_core::UndoAction::MoveCellsWithFormulas {
                sheet_idx: s_idx,
                cell_changes,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
            });
        self.wb.dirty = true;
        self.recalc_if_needed();
        if self.wb.sheets[s_idx].filter.has_active_rules() {
            self.wb.recompute_filter(s_idx);
        }
        self.selected_extra_rows.clear();
        self.selected_extra_cols.clear();
        self.is_full_row_selection = false;
        self.is_full_col_selection = false;
        self.selection.anchor = CellCoord { row: dst_r0, col: dst_c0 };
        self.selection.focus = CellCoord {
            row: dst_r0 + rows - 1,
            col: dst_c0 + cols - 1,
        };
        self.sync_formula_bar_from_selection();
        self.status_message = format!(
            "{}×{} hücre taşındı ({}{}:{}{})",
            rows,
            cols,
            col_index_to_letters(dst_c0),
            dst_r0 + 1,
            col_index_to_letters(dst_c0 + cols - 1),
            dst_r0 + rows
        );
    }

    /// `Ctrl+D` (Aşağı Doldur): seçimin en üst satırını altındaki seçili satırlara formül kaydırarak kopyalar.
    /// `Ctrl+D` (Aşağı Doldur): tam satır/sütun/tüm sayfa seçimlerinde gerçek veri sınırına ve 200.000 hücre üst sınırına kıstırır.
    pub fn fill_down(&mut self) {
        let (r0, r1, c0, c1) = self.selection.normalized();
        if r1 <= r0 {
            return;
        }
        let s_idx = self.wb.active_sheet;
        let data_rows = self.wb.sheets[s_idx].row_count;
        let data_cols = self.wb.sheets[s_idx].col_count();
        let vis_data_rows = self.wb.sheets[s_idx].filter.visible_row_count(data_rows);
        let is_huge_r = self.is_select_all
            || self.is_full_col_selection
            || (r0 == 0 && r1 >= vis_data_rows && (r1 - r0) >= 500);
        let is_huge_c = self.is_select_all
            || self.is_full_row_selection
            || (c0 == 0 && c1 >= data_cols && (c1 - c0) >= 200);
        let eff_r1 = if is_huge_r {
            r1.min(vis_data_rows.saturating_sub(1))
        } else {
            r1
        };
        let eff_c1 = if is_huge_c {
            c1.min(data_cols.saturating_sub(1))
        } else {
            c1
        };
        let clamped_to_data = eff_r1 < r1 || eff_c1 < c1;
        if eff_r1 <= r0 || eff_c1 < c0 {
            if clamped_to_data {
                self.status_message =
                    "Aşağı doldurma mevcut veri sınırıyla kısıtlandı (doldurulacak hücre yok)."
                        .to_string();
            }
            return;
        }
        self.apply_fill_handle((r0, r0, c0, eff_c1), eff_r1, eff_c1);
        if clamped_to_data && !self.status_message.contains("kısıtlandı") {
            self.status_message
                .push_str(" (tam seçim veri sınırıyla kısıtlandı)");
        }
    }

    /// `Ctrl+R` (Sağa Doldur): tam satır/sütun/tüm sayfa seçimlerinde gerçek veri sınırına ve 200.000 hücre üst sınırına kıstırır.
    pub fn fill_right(&mut self) {
        let (r0, r1, c0, c1) = self.selection.normalized();
        if c1 <= c0 {
            return;
        }
        let s_idx = self.wb.active_sheet;
        let data_rows = self.wb.sheets[s_idx].row_count;
        let data_cols = self.wb.sheets[s_idx].col_count();
        let vis_data_rows = self.wb.sheets[s_idx].filter.visible_row_count(data_rows);
        let is_huge_r = self.is_select_all
            || self.is_full_col_selection
            || (r0 == 0 && r1 >= vis_data_rows && (r1 - r0) >= 500);
        let is_huge_c = self.is_select_all
            || self.is_full_row_selection
            || (c0 == 0 && c1 >= data_cols && (c1 - c0) >= 200);
        let eff_r1 = if is_huge_r {
            r1.min(vis_data_rows.saturating_sub(1))
        } else {
            r1
        };
        let eff_c1 = if is_huge_c {
            c1.min(data_cols.saturating_sub(1))
        } else {
            c1
        };
        let clamped_to_data = eff_r1 < r1 || eff_c1 < c1;
        if eff_c1 <= c0 || eff_r1 < r0 {
            if clamped_to_data {
                self.status_message =
                    "Sağa doldurma mevcut veri sınırıyla kısıtlandı (doldurulacak hücre yok)."
                        .to_string();
            }
            return;
        }
        self.apply_fill_handle((r0, eff_r1, c0, c0), eff_r1, eff_c1);
        if clamped_to_data && !self.status_message.contains("kısıtlandı") {
            self.status_message
                .push_str(" (tam seçim veri sınırıyla kısıtlandı)");
        }
    }

    /// Doldurma tutamacı (Fill Handle) işlemini 4 yönde (Aşağı, Yukarı, Sağa, Sola) uygular:
    /// - Kaynakta formül varsa satır/sütun ofsetine göre `$` kilidine saygılı olarak kaydırır!
    /// - Sayısal seri, tek tarih `+1`, Türkçe gün/ay serileri ve taşma-güvenli metin+sayı üretir.
    /// - Veri doğrulama, sayfa koruması, dinamik dizi taşma temizliği, 200.000 hücre güvenlik sınırı ve tek atomik `Ctrl+Z` desteklidir.
    pub fn apply_fill_handle(
        &mut self,
        src: (usize, usize, usize, usize),
        target_vr: usize,
        target_col: usize,
    ) {
        const MAX_FILL_CELLS: usize = 200_000;
        let (sr0, sr1, sc0, sc1) = src;
        let mut target_vr = target_vr.min(crate::grid::EXCEL_MAX_ROWS - 1);
        let mut target_col = target_col.min(crate::grid::EXCEL_MAX_COLS - 1);
        let mut clamped_by_cap = false;
        let s_idx = self.wb.active_sheet;
        let mut touched = 0usize;
        let mut skipped_locked = 0usize;
        let mut skipped_validation = 0usize;
        let mut any_formula = false;
        // Tek atomik Ctrl+Z / Ctrl+Y kaydı için eski durumları topla
        let mut undo_snaps: Vec<(
            usize,
            usize,
            CellValue,
            anvilgrid_core::StyleId,
            Option<String>,
        )> = Vec::new();

        if target_vr > sr1 || target_vr < sr0 {
            // Dikey doldurma (Aşağı: target_vr > sr1, Yukarı: target_vr < sr0)
            let cols_w = (sc1.saturating_sub(sc0) + 1).max(1);
            let max_rows_allowed = (MAX_FILL_CELLS / cols_w).max(1);
            if target_vr > sr1 && (target_vr - sr1) > max_rows_allowed {
                target_vr = sr1 + max_rows_allowed;
                clamped_by_cap = true;
            } else if target_vr < sr0 && (sr0 - target_vr) > max_rows_allowed {
                target_vr = sr0.saturating_sub(max_rows_allowed);
                clamped_by_cap = true;
            }
            let src_len = sr1 - sr0 + 1;
            let dst_vrs: Vec<usize> = if target_vr > sr1 {
                ((sr1 + 1)..=target_vr).collect()
            } else {
                (target_vr..sr0).rev().collect()
            };
            for c in sc0..=sc1 {
                let mut src_vals = Vec::with_capacity(src_len);
                let mut src_formulas: Vec<Option<String>> = Vec::with_capacity(src_len);
                let mut src_styles = Vec::with_capacity(src_len);
                for vr in sr0..=sr1 {
                    let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
                    src_vals.push(self.wb.sheets[s_idx].get_cell(pr, c, &self.wb.string_pool));
                    src_formulas.push(
                        self.wb.sheets[s_idx]
                            .formulas
                            .get(&(pr as u32, c as u32))
                            .cloned(),
                    );
                    src_styles.push(self.wb.sheets[s_idx].get_style_id(pr, c));
                }

                for &vr in &dst_vrs {
                    let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
                    if self.wb.is_cell_locked(s_idx, pr, c) {
                        skipped_locked += 1;
                        continue;
                    }
                    let step = vr as isize - sr0 as isize;
                    let src_idx = step.rem_euclid(src_len as isize) as usize;
                    let src_pr = self.wb.sheets[s_idx].visual_to_physical_row(sr0 + src_idx);

                    let candidate_formula = src_formulas[src_idx].as_ref().map(|f| {
                        let dr = pr as isize - src_pr as isize;
                        anvilgrid_formula::shift_formula_references(f, dr, 0)
                    });
                    let candidate_val = if candidate_formula.is_none() {
                        Some(infer_fill_value_signed(&src_vals, step))
                    } else {
                        None
                    };

                    if let Some(dv) = self.wb.sheets[s_idx].validation_for_cell(pr, c) {
                        let check_str = if let Some(ref f) = candidate_formula {
                            f.clone()
                        } else {
                            cell_value_to_validation_str(
                                candidate_val.as_ref().unwrap_or(&CellValue::Empty),
                            )
                        };
                        if dv.validate(&check_str).is_err() {
                            skipped_validation += 1;
                            continue;
                        }
                    }

                    if undo_snaps.len() < 100_000 {
                        let old_val = if self.wb.sheets[s_idx]
                            .spill_sources
                            .contains_key(&(pr as u32, c as u32))
                        {
                            CellValue::Empty
                        } else {
                            self.wb.sheets[s_idx].get_cell(pr, c, &self.wb.string_pool)
                        };
                        undo_snaps.push((
                            pr,
                            c,
                            old_val,
                            self.wb.sheets[s_idx].get_style_id(pr, c),
                            self.wb.sheets[s_idx]
                                .formulas
                                .get(&(pr as u32, c as u32))
                                .cloned(),
                        ));
                    }
                    self.wb.sheets[s_idx].clear_spill_for_anchor(pr, c, &mut self.wb.string_pool);
                    if let Some(shifted) = candidate_formula {
                        self.wb.sheets[s_idx].ensure_dimensions(pr + 1, c + 1);
                        self.wb.sheets[s_idx]
                            .formulas
                            .insert((pr as u32, c as u32), shifted);
                        any_formula = true;
                    } else if let Some(v) = candidate_val {
                        self.wb.sheets[s_idx].formulas.remove(&(pr as u32, c as u32));
                        self.wb.sheets[s_idx].set_cell_raw(pr, c, v, &mut self.wb.string_pool);
                    }
                    self.wb.sheets[s_idx].set_style_id(pr, c, src_styles[src_idx]);
                    touched += 1;
                }
            }
            if target_vr > sr1 {
                self.selection.anchor = CellCoord { row: sr0, col: sc0 };
                self.selection.focus = CellCoord {
                    row: target_vr,
                    col: sc1,
                };
            } else {
                self.selection.anchor = CellCoord {
                    row: target_vr,
                    col: sc0,
                };
                self.selection.focus = CellCoord { row: sr1, col: sc1 };
            }
        } else if target_col > sc1 || target_col < sc0 {
            // Yatay doldurma (Sağa: target_col > sc1, Sola: target_col < sc0)
            let rows_h = (sr1.saturating_sub(sr0) + 1).max(1);
            let max_cols_allowed = (MAX_FILL_CELLS / rows_h).max(1);
            if target_col > sc1 && (target_col - sc1) > max_cols_allowed {
                target_col = sc1 + max_cols_allowed;
                clamped_by_cap = true;
            } else if target_col < sc0 && (sc0 - target_col) > max_cols_allowed {
                target_col = sc0.saturating_sub(max_cols_allowed);
                clamped_by_cap = true;
            }
            let src_len = sc1 - sc0 + 1;
            let dst_cols: Vec<usize> = if target_col > sc1 {
                ((sc1 + 1)..=target_col).collect()
            } else {
                (target_col..sc0).rev().collect()
            };
            for vr in sr0..=sr1 {
                let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
                let mut src_vals = Vec::with_capacity(src_len);
                let mut src_formulas: Vec<Option<String>> = Vec::with_capacity(src_len);
                let mut src_styles = Vec::with_capacity(src_len);
                for c in sc0..=sc1 {
                    src_vals.push(self.wb.sheets[s_idx].get_cell(pr, c, &self.wb.string_pool));
                    src_formulas.push(
                        self.wb.sheets[s_idx]
                            .formulas
                            .get(&(pr as u32, c as u32))
                            .cloned(),
                    );
                    src_styles.push(self.wb.sheets[s_idx].get_style_id(pr, c));
                }

                for &c in &dst_cols {
                    if self.wb.is_cell_locked(s_idx, pr, c) {
                        skipped_locked += 1;
                        continue;
                    }
                    let step = c as isize - sc0 as isize;
                    let src_idx = step.rem_euclid(src_len as isize) as usize;
                    let src_c = sc0 + src_idx;

                    let candidate_formula = src_formulas[src_idx].as_ref().map(|f| {
                        let dc = c as isize - src_c as isize;
                        anvilgrid_formula::shift_formula_references(f, 0, dc)
                    });
                    let candidate_val = if candidate_formula.is_none() {
                        Some(infer_fill_value_signed(&src_vals, step))
                    } else {
                        None
                    };

                    if let Some(dv) = self.wb.sheets[s_idx].validation_for_cell(pr, c) {
                        let check_str = if let Some(ref f) = candidate_formula {
                            f.clone()
                        } else {
                            cell_value_to_validation_str(
                                candidate_val.as_ref().unwrap_or(&CellValue::Empty),
                            )
                        };
                        if dv.validate(&check_str).is_err() {
                            skipped_validation += 1;
                            continue;
                        }
                    }

                    if undo_snaps.len() < 100_000 {
                        let old_val = if self.wb.sheets[s_idx]
                            .spill_sources
                            .contains_key(&(pr as u32, c as u32))
                        {
                            CellValue::Empty
                        } else {
                            self.wb.sheets[s_idx].get_cell(pr, c, &self.wb.string_pool)
                        };
                        undo_snaps.push((
                            pr,
                            c,
                            old_val,
                            self.wb.sheets[s_idx].get_style_id(pr, c),
                            self.wb.sheets[s_idx]
                                .formulas
                                .get(&(pr as u32, c as u32))
                                .cloned(),
                        ));
                    }
                    self.wb.sheets[s_idx].clear_spill_for_anchor(pr, c, &mut self.wb.string_pool);
                    if let Some(shifted) = candidate_formula {
                        self.wb.sheets[s_idx].ensure_dimensions(pr + 1, c + 1);
                        self.wb.sheets[s_idx]
                            .formulas
                            .insert((pr as u32, c as u32), shifted);
                        any_formula = true;
                    } else if let Some(v) = candidate_val {
                        self.wb.sheets[s_idx].formulas.remove(&(pr as u32, c as u32));
                        self.wb.sheets[s_idx].set_cell_raw(pr, c, v, &mut self.wb.string_pool);
                    }
                    self.wb.sheets[s_idx].set_style_id(pr, c, src_styles[src_idx]);
                    touched += 1;
                }
            }
            if target_col > sc1 {
                self.selection.anchor = CellCoord { row: sr0, col: sc0 };
                self.selection.focus = CellCoord {
                    row: sr1,
                    col: target_col,
                };
            } else {
                self.selection.anchor = CellCoord {
                    row: sr0,
                    col: target_col,
                };
                self.selection.focus = CellCoord { row: sr1, col: sc1 };
            }
        }

        if touched > 0 {
            self.wb.sheets[s_idx].finalize_dimensions();
            self.wb.bump_formula_version();
            if any_formula
                || self
                    .wb
                    .sheets
                    .iter()
                    .any(|s| !s.formulas.is_empty() || !s.spill_ranges.is_empty())
            {
                self.recalc_if_needed();
            }
            let mut changes = Vec::with_capacity(undo_snaps.len());
            for (pr, c, old_val, old_sid, old_f) in undo_snaps {
                let new_val = self.wb.sheets[s_idx].get_cell(pr, c, &self.wb.string_pool);
                let new_sid = self.wb.sheets[s_idx].get_style_id(pr, c);
                let new_f = self.wb.sheets[s_idx]
                    .formulas
                    .get(&(pr as u32, c as u32))
                    .cloned();
                if old_val != new_val || old_sid != new_sid || old_f != new_f {
                    changes.push((pr, c, old_val, new_val, old_sid, new_sid, old_f, new_f));
                }
            }
            if !changes.is_empty() {
                self.wb.undo_stack.push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes,
                });
            }
            self.wb.dirty = true;
            self.sync_formula_bar_from_selection();
            self.status_message = if clamped_by_cap {
                format!(
                    "{} hücre dolduruldu (güvenlik sınırı 200.000 hücreyle kısıtlandı)",
                    touched
                )
            } else if skipped_locked > 0 || skipped_validation > 0 {
                format!(
                    "{} hücre dolduruldu ({} kilitli, {} doğrulama dışı atlandı)",
                    touched, skipped_locked, skipped_validation
                )
            } else {
                format!(
                    "{} hücre otomatik dolduruldu (Ctrl+Z ile geri alınabilir)",
                    touched
                )
            };
        } else if skipped_validation > 0 {
            self.status_message = format!(
                "Otomatik doldurma reddedildi — {} hücre Veri Doğrulama kuralına uymadı.",
                skipped_validation
            );
            self.last_validation_error = true;
        } else if skipped_locked > 0 {
            self.status_message =
                "Sayfa korumalı! Kilitli hücreler otomatik doldurulamadı.".to_string();
        }
    }

    pub fn start_open_file_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(
                "Elektronik Tablo Dosyaları",
                &[
                    "xlsx", "xlsm", "xltx", "xltm", "xlsb", "xls", "xlt", "ods", "csv", "tsv",
                    "txt", "xml", "htm", "html", "mht", "mhtml",
                ],
            )
            .add_filter(
                "Excel Dosyaları",
                &["xlsx", "xlsm", "xltx", "xltm", "xlsb", "xls", "xlt", "xml"],
            )
            .add_filter("Metin / Web Tabloları", &["csv", "tsv", "txt", "htm", "html", "mht", "mhtml"])
            .add_filter("Tüm Dosyalar", &["*"])
            .pick_file()
        {
            self.open_path_async(path);
        }
    }

    /// Desteklenen gömülü görsel dosya uzantıları (Ekle → Resim Ekle & sürükle-bırak).
    pub const SUPPORTED_IMAGE_EXTENSIONS: &'static [&'static str] = &[
        "jpg", "jpeg", "jfif", "png", "bmp", "gif", "webp", "tif", "tiff", "ico",
    ];

    /// Dosya seçici ile aktif hücreye görsel ekler (`Ekle → Resim Ekle`).
    pub fn open_insert_image_dialog(&mut self) {
        if self.wb.active_sheet().protected {
            self.status_message =
                "Sayfa korumalı! Korumalı sayfaya görsel eklenemez (Gözden Geçir → Korumayı Kaldır)."
                    .to_string();
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Görsel Dosyaları", Self::SUPPORTED_IMAGE_EXTENSIONS)
            .add_filter("Tüm Dosyalar", &["*"])
            .pick_file()
        {
            if let Err(e) = self.insert_image_from_path(&path) {
                self.status_message = e;
            }
        }
    }

    /// Diskteki bir görseli (`JPG`/`PNG`/`BMP`/`GIF`/`WebP`/`TIFF`/`ICO`) aktif hücreye gömer.
    pub fn insert_image_from_path(&mut self, path: &Path) -> Result<(), String> {
        const MAX_IMAGE_FILE_BYTES: u64 = 16 * 1024 * 1024;
        let meta = std::fs::metadata(path)
            .map_err(|e| format!("Görsel okunamadı ({}): {}", path.display(), e))?;
        if meta.len() == 0 {
            return Err("Boş görsel dosyası eklenemedi.".to_string());
        }
        if meta.len() > MAX_IMAGE_FILE_BYTES {
            return Err(format!(
                "Görsel dosyası 16 MiB sınırını aşıyor ({:.1} MiB).",
                meta.len() as f64 / (1024.0 * 1024.0)
            ));
        }
        let bytes = std::fs::read(path)
            .map_err(|e| format!("Görsel okunamadı ({}): {}", path.display(), e))?;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Görsel")
            .to_string();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        self.insert_image_bytes(name, ext, bytes)
    }

    /// Ham görsel baytlarını aktif hücreye doğal en-boy oranıyla (en fazla 480px) gömer.
    pub fn insert_image_bytes(
        &mut self,
        name: impl Into<String>,
        ext_hint: impl Into<String>,
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
        const MAX_IMAGES_PER_SHEET: usize = 256;
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            let msg = "Sayfa korumalı! Korumalı sayfaya görsel eklenemez (Gözden Geçir → Korumayı Kaldır)."
                .to_string();
            self.status_message = msg.clone();
            return Err(msg);
        }
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            return Err("Görsel boyutu geçersiz (en fazla 16 MiB).".to_string());
        }
        if self.wb.sheets[s_idx].images.len() >= MAX_IMAGES_PER_SHEET {
            return Err("Sayfa başına en fazla 256 gömülü görsel eklenebilir.".to_string());
        }
        let dyn_img = image::load_from_memory(&bytes)
            .map_err(|e| format!("Görsel çözümlenemedi: {}", e))?;
        let (mut nat_w, mut nat_h) = (dyn_img.width().max(1), dyn_img.height().max(1));
        if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
            let orient = crate::grid::read_jpeg_exif_orientation(&bytes);
            if matches!(orient, 5..=8) {
                std::mem::swap(&mut nat_w, &mut nat_h);
            }
        }
        let scale = (480.0 / nat_w as f32).min(480.0 / nat_h as f32).min(1.0);
        let disp_w = ((nat_w as f32 * scale).round() as u32).clamp(32, 1200);
        let disp_h = ((nat_h as f32 * scale).round() as u32).clamp(24, 900);

        let mut ext = ext_hint.into().to_ascii_lowercase();
        if !Self::SUPPORTED_IMAGE_EXTENSIONS.contains(&ext.as_str()) {
            ext = match image::guess_format(&bytes) {
                Ok(image::ImageFormat::Jpeg) => "jpg".to_string(),
                Ok(image::ImageFormat::Png) => "png".to_string(),
                Ok(image::ImageFormat::Bmp) => "bmp".to_string(),
                Ok(image::ImageFormat::Gif) => "gif".to_string(),
                Ok(image::ImageFormat::WebP) => "webp".to_string(),
                Ok(image::ImageFormat::Tiff) => "tiff".to_string(),
                Ok(image::ImageFormat::Ico) => "ico".to_string(),
                _ => "png".to_string(),
            };
        }

        let vr = self.selection.anchor.row;
        let anchor_row = self.wb.sheets[s_idx]
            .visual_to_physical_row(vr)
            .min(crate::grid::EXCEL_MAX_ROWS - 1);
        let anchor_col = self.selection.anchor.col.min(crate::grid::EXCEL_MAX_COLS - 1);
        let name_str = name.into();
        self.wb.sheets[s_idx].images.push(anvilgrid_core::EmbeddedImage {
            name: name_str.clone(),
            ext,
            anchor_row,
            anchor_col,
            width_px: disp_w,
            height_px: disp_h,
            bytes,
        });
        let new_idx = self.wb.sheets[s_idx].images.len() - 1;
        self.wb.sheets[s_idx].bump_layout_revision();
        self.wb.dirty = true;
        self.show_floating_objects = true;
        self.selected_floating_obj = Some(FloatingObjId::Image(new_idx));
        self.status_message = format!(
            "Görsel eklendi: {} ({}×{} px — {}{})",
            name_str,
            disp_w,
            disp_h,
            col_index_to_letters(anchor_col),
            anchor_row + 1
        );
        Ok(())
    }

    /// Pano RGBA bitmap piksellerini kayıpsız PNG'ye kodlayıp aktif hücreye gömer.
    pub fn paste_rgba_image(&mut self, width: u32, height: u32, rgba: Vec<u8>) -> Result<(), String> {
        let Some(img) = image::RgbaImage::from_raw(width, height, rgba) else {
            return Err("Pano görsel boyutları geçersiz.".to_string());
        };
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .map_err(|e| format!("Pano görseli PNG'ye kodlanamadı: {}", e))?;
        self.insert_image_bytes("Pano Görseli.png", "png", png_bytes)
    }

    pub fn start_open_csv_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Metin / CSV Dosyaları", &["csv", "tsv", "txt"])
            .add_filter("Tüm Dosyalar", &["*"])
            .pick_file()
        {
            self.open_path_async(path);
        }
    }

    pub fn open_path_async(&mut self, path: PathBuf) {
        if self.busy_label.is_some() {
            return;
        }
        crate::diagnostics::set_last_cmd(crate::diagnostics::CmdTag::Open);
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("dosya")
            .to_string();
        if !path.to_string_lossy().ends_with("autorecover.xlsx") {
            crate::persistence::record_recent_file(&mut self.recent_files, &path);
        }
        self.busy_label = Some(format!("Açılıyor: {} ...", fname));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                anvilgrid_io::open_workbook(&path).map_err(|e| e.to_string())
            })) {
                Ok(r) => r,
                Err(_) => Err("Dosya okunurken beklenmeyen bir hata oluştu".to_string()),
            };
            let _ = tx.send(BgTaskResult::OpenedWorkbook {
                result: res,
                elapsed_ms: t0.elapsed().as_millis(),
            });
        });
    }

    /// Dosyayı kaydeder; kullanıcı dosya diyaloğunu iptal ederse veya hata olursa `false` döner.
    pub fn save_current_or_prompt(&mut self, save_as: bool) -> bool {
        if self.busy_label.is_some() {
            return false;
        }
        let target = if !save_as {
            self.wb.file_path.clone()
        } else {
            None
        };

        let path = match target {
            Some(p)
                if matches!(
                    p.extension().and_then(|e| e.to_str()).map(|s| s.to_lowercase()).as_deref(),
                    Some("xlsx" | "csv" | "tsv")
                ) =>
            {
                p
            }
            _ => match rfd::FileDialog::new()
                .set_file_name("kitap.xlsx")
                .add_filter("Elektronik Tablo Çalışma Kitabı (*.xlsx)", &["xlsx"])
                .add_filter("PDF Belgesi (*.pdf)", &["pdf"])
                .add_filter("CSV (Noktalı Virgül — Türkçe) (*.csv)", &["csv"])
                .add_filter("TSV (Sekme Ayırmalı) (*.tsv)", &["tsv"])
                .save_file()
            {
                Some(p) => p,
                None => return false,
            },
        };

        // G22: Kaydetmeden önce tüm kirli formülleri yeniden hesapla ki `.xlsx` taze değerlerle yazılsın!
        if self.wb.sheets.iter().any(|s| !s.formulas.is_empty()) {
            anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        }
        let is_pdf_export = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.eq_ignore_ascii_case("pdf"))
            .unwrap_or(false);
        let t0 = Instant::now();
        crate::diagnostics::set_last_cmd(crate::diagnostics::CmdTag::Save);
        match anvilgrid_io::save_workbook(&self.wb, &path) {
            Ok(()) => {
                let elapsed_ms = t0.elapsed().as_millis();
                crate::diagnostics::record_op_timing(
                    "save",
                    elapsed_ms,
                    &format!("sheets={}", self.wb.sheets.len()),
                );
                if !is_pdf_export {
                    self.wb.file_path = Some(path.clone());
                    self.wb.mark_clean();
                    self.last_autorecovered_rev = self.workbook_change_rev();
                    self.last_autorecover_save = Instant::now();
                    crate::persistence::record_recent_file(&mut self.recent_files, &path);
                    crate::persistence::clear_autorecover();
                }
                self.status_message = format!(
                    "{}: {} ({} ms)",
                    if is_pdf_export { "PDF olarak dışa aktarıldı" } else { "Kaydedildi" },
                    path.file_name().and_then(|s| s.to_str()).unwrap_or(""),
                    elapsed_ms
                );
                true
            }
            Err(e) => {
                self.status_message = format!("Kaydetme hatası: {}", e);
                false
            }
        }
    }

    pub fn export_visible_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("filtrelenmis_veri.xlsx")
            .add_filter("Elektronik Tablo Çalışma Kitabı (*.xlsx)", &["xlsx"])
            .add_filter("CSV (*.csv)", &["csv"])
            .save_file()
        else {
            return;
        };
        let t0 = Instant::now();
        let s_idx = self.wb.active_sheet;
        match anvilgrid_io::export_visible_rows(&self.wb, s_idx, &path) {
            Ok(()) => {
                self.status_message = format!(
                    "Yalnızca görünür satırlar dışa aktarıldı: {} ({} ms)",
                    path.file_name().and_then(|s| s.to_str()).unwrap_or(""),
                    t0.elapsed().as_millis()
                );
            }
            Err(e) => {
                self.status_message = format!("Dışa aktarma hatası: {}", e);
            }
        }
    }

    /// MS Excel 365 Yazdır (`Ctrl+P`) penceresini açar ve kurulu Windows yazıcılarını listeler.
    pub fn start_async_printer_discovery(&mut self) {
        if self.print_dialog.printers.is_empty() {
            self.print_dialog.printers = vec![
                "Varsayılan Yazıcı".to_string(),
                "Microsoft Print to PDF".to_string(),
            ];
        }
        #[cfg(target_os = "windows")]
        if !cfg!(test) && !self.print_dialog.printers_loading {
            let (tx, rx) = std::sync::mpsc::channel();
            self.print_dialog.printers_rx = Some(rx);
            self.print_dialog.printers_loading = true;
            std::thread::spawn(move || {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                let mut list = vec!["Varsayılan Yazıcı".to_string()];
                if let Ok(out) = std::process::Command::new("powershell.exe")
                    .args([
                        "-NoProfile",
                        "-WindowStyle",
                        "Hidden",
                        "-Command",
                        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; Get-Printer | Select-Object -ExpandProperty Name",
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                {
                    for ln in String::from_utf8_lossy(&out.stdout).lines() {
                        let name = ln.trim();
                        if !name.is_empty() && !list.iter().any(|x| x == name) {
                            list.push(name.to_string());
                        }
                    }
                }
                if !list.iter().any(|x| x.contains("PDF")) {
                    list.push("Microsoft Print to PDF".to_string());
                }
                let _ = tx.send(list);
            });
        }
    }

    pub fn poll_async_printers(&mut self) {
        let recv_res = self
            .print_dialog
            .printers_rx
            .as_ref()
            .map(|rx| rx.try_recv());
        match recv_res {
            Some(Ok(list)) => {
                if !list.is_empty() {
                    if !list.iter().any(|p| p == &self.print_dialog.selected_printer) {
                        self.print_dialog.selected_printer = list[0].clone();
                    }
                    self.print_dialog.printers = list;
                }
                self.print_dialog.printers_rx = None;
                self.print_dialog.printers_loading = false;
            }
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                self.print_dialog.printers_rx = None;
                self.print_dialog.printers_loading = false;
            }
            _ => {}
        }
    }

    pub fn open_print_dialog(&mut self) {
        if self.editing || self.formula_bar_focused {
            self.commit_edit();
        }
        if self.print_dialog.printers.is_empty() {
            self.start_async_printer_discovery();
        }
        // Ölçeklendirmeyi aktif sayfanın `fit_to_width` ayarıyla simetrik eşitle
        let fit = self.wb.active_sheet().page_setup.fit_to_width;
        if fit && self.print_dialog.scaling_idx == 0 {
            self.print_dialog.scaling_idx = 1;
        } else if !fit && self.print_dialog.scaling_idx == 1 {
            self.print_dialog.scaling_idx = 0;
        }
        self.sync_print_sheet_flags();
        self.print_dialog.cached_plan_key = 0;
        self.print_dialog.preview_page = 0;
        self.print_dialog.open = true;
    }

    /// Çoklu çalışma sayfası seçim bayraklarını mevcut çalışma kitabının sayfa sayısıyla eşitler.
    pub fn sync_print_sheet_flags(&mut self) {
        let n = self.wb.sheets.len();
        if self.print_dialog.selected_sheet_flags.len() != n {
            self.print_dialog.selected_sheet_flags = vec![false; n];
            if self.wb.active_sheet < n {
                self.print_dialog.selected_sheet_flags[self.wb.active_sheet] = true;
            }
        }
    }

    /// Yazdır önizlemesi için önbellekli baskı sayfası planını döndürür (60-FPS akıcılık, kopyasız dilim).
    pub fn cached_print_pages(&mut self) -> &[anvilgrid_io::html_export::ExcelPrintPagePlan] {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.wb.active_sheet.hash(&mut h);
        self.wb.sheets.len().hash(&mut h);
        self.wb.undo_stack.undo_len().hash(&mut h);
        self.wb.undo_stack.can_redo().hash(&mut h);
        self.wb.dirty.hash(&mut h);
        for sh in &self.wb.sheets {
            sh.name.hash(&mut h);
            sh.row_count.hash(&mut h);
            sh.col_count().hash(&mut h);
            sh.data_revision.hash(&mut h);
            sh.layout_revision.hash(&mut h);
            sh.filter_revision.hash(&mut h);
            sh.formulas.len().hash(&mut h);
            sh.merged_ranges.len().hash(&mut h);
            sh.hidden_rows.len().hash(&mut h);
            sh.hidden_cols.len().hash(&mut h);
            sh.filter.visible_row_count(sh.row_count).hash(&mut h);
            sh.page_setup.landscape.hash(&mut h);
            std::mem::discriminant(&sh.page_setup.paper_size).hash(&mut h);
            std::mem::discriminant(&sh.page_setup.margin_preset).hash(&mut h);
            sh.page_setup.margin_top_mm.hash(&mut h);
            sh.page_setup.margin_bottom_mm.hash(&mut h);
            sh.page_setup.margin_left_mm.hash(&mut h);
            sh.page_setup.margin_right_mm.hash(&mut h);
            sh.page_setup.print_gridlines.hash(&mut h);
            sh.page_setup.print_area.hash(&mut h);
            sh.print_area.hash(&mut h);
            sh.manual_row_breaks.hash(&mut h);
            sh.manual_col_breaks.hash(&mut h);
        }
        self.print_dialog.scope_idx.hash(&mut h);
        self.print_dialog.scaling_idx.hash(&mut h);
        self.print_dialog.visible_only.hash(&mut h);
        self.print_dialog.print_headers.hash(&mut h);
        self.print_dialog.repeat_header_row.hash(&mut h);
        self.print_dialog.header_text.trim().is_empty().hash(&mut h);
        self.print_dialog.footer_text.trim().is_empty().hash(&mut h);
        self.print_dialog.selected_sheet_flags.hash(&mut h);
        self.selection.normalized().hash(&mut h);
        let key = h.finish().max(1);
        if self.print_dialog.cached_plan_key == key && !self.print_dialog.cached_pages.is_empty() {
            return &self.print_dialog.cached_pages;
        }
        let mut opts = self.build_excel_print_options_base(false);
        opts.selected_pages = None;
        let pages = anvilgrid_io::html_export::build_excel_print_pages(
            &self.wb,
            self.wb.active_sheet,
            &opts,
        );
        self.print_dialog.cached_plan_key = key;
        self.print_dialog.cached_pages = pages;
        &self.print_dialog.cached_pages
    }

    fn build_excel_print_options_base(&self, auto_print: bool) -> anvilgrid_io::html_export::ExcelPrintOptions {
        let s_idx = self.wb.active_sheet;
        let sheet = &self.wb.sheets[s_idx];
        let scope = match self.print_dialog.scope_idx {
            1 => anvilgrid_io::html_export::ExcelPrintScope::EntireWorkbook,
            2 => {
                let (vr0, vr1, c0, c1) = self.selection.normalized();
                if sheet.filter.has_active_rules()
                    || sheet.filter.physical_row(vr0) != Some(vr0)
                    || sheet.filter.physical_row(vr1) != Some(vr1)
                {
                    let mut phys_rows = Vec::new();
                    for vr in vr0..=vr1 {
                        if let Some(pr) = sheet.filter.physical_row(vr) {
                            phys_rows.push(pr);
                        }
                    }
                    anvilgrid_io::html_export::ExcelPrintScope::SelectionRows {
                        phys_rows,
                        c0: c0.min(c1),
                        c1: c0.max(c1),
                    }
                } else {
                    let pr0 = sheet.visual_to_physical_row(vr0);
                    let pr1 = sheet.visual_to_physical_row(vr1);
                    anvilgrid_io::html_export::ExcelPrintScope::Selection((
                        pr0.min(pr1),
                        c0.min(c1),
                        pr0.max(pr1),
                        c0.max(c1),
                    ))
                }
            }
            3 => {
                let chosen: Vec<usize> = self
                    .print_dialog
                    .selected_sheet_flags
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &on)| if on && i < self.wb.sheets.len() { Some(i) } else { None })
                    .collect();
                anvilgrid_io::html_export::ExcelPrintScope::SelectedSheets(chosen)
            }
            _ => anvilgrid_io::html_export::ExcelPrintScope::ActiveSheet,
        };
        let scaling = match self.print_dialog.scaling_idx {
            0 => anvilgrid_io::html_export::ExcelPrintScaling::NoScaling,
            2 => anvilgrid_io::html_export::ExcelPrintScaling::FitSheetOnePage,
            _ => anvilgrid_io::html_export::ExcelPrintScaling::FitAllColumnsOnePage,
        };
        anvilgrid_io::html_export::ExcelPrintOptions {
            scope,
            scaling,
            visible_only: self.print_dialog.visible_only,
            print_gridlines: sheet.page_setup.print_gridlines,
            print_headers: self.print_dialog.print_headers,
            repeat_header_row: self.print_dialog.repeat_header_row,
            black_and_white: self.print_dialog.black_and_white,
            header_text: self.print_dialog.header_text.clone(),
            footer_text: self.print_dialog.footer_text.clone(),
            auto_print,
            selected_pages: None,
            rows_per_page: 0,
            copies: self.print_dialog.copies.clamp(1, 99),
            printer_name: self.print_dialog.selected_printer.clone(),
            custom_margins_mm: Some(sheet.page_setup.effective_margins_mm()),
        }
    }

    /// Geçerli Yazdır penceresi ayarlarından `ExcelPrintOptions` oluşturur (sayfa aralığı ve çoklu sayfa seçimi dahil).
    pub fn build_excel_print_options(&self, auto_print: bool) -> anvilgrid_io::html_export::ExcelPrintOptions {
        let s_idx = self.wb.active_sheet;
        let mut opts = self.build_excel_print_options_base(auto_print);
        let total_pages = anvilgrid_io::html_export::build_excel_print_pages(&self.wb, s_idx, &opts)
            .len()
            .max(1);
        opts.selected_pages = match self.print_dialog.page_range_mode {
            1 => Some(vec![self.print_dialog.preview_page.min(total_pages - 1) + 1]),
            2 => match anvilgrid_io::html_export::parse_page_range_spec(
                &self.print_dialog.page_range_text,
                total_pages,
            ) {
                Ok(v) => Some(v),
                Err(_) => Some(Vec::new()),
            },
            _ => None,
        };
        opts
    }

    /// Aktif çalışma kitabını Excel Yazdır ayarlarıyla doğrudan Windows Yazdır önizlemesine gönderir.
    pub fn execute_print_now(&mut self) -> Option<PathBuf> {
        if self.print_dialog.scope_idx == 3
            && !self.print_dialog.selected_sheet_flags.iter().any(|&on| on)
        {
            self.status_message = "Yazdırmak için en az bir çalışma sayfası seçin".to_string();
            return None;
        }
        let opts = self.build_excel_print_options(true);
        if matches!(&opts.selected_pages, Some(v) if v.is_empty()) {
            self.status_message = "Geçersiz sayfa aralığı — lütfen geçerli sayfa numaraları girin".to_string();
            return None;
        }
        let dir = std::env::temp_dir().join("AnvilGrid_Print");
        let _ = std::fs::create_dir_all(&dir);
        let safe_name: String = self
            .wb
            .active_sheet()
            .name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let base = if safe_name.is_empty() { "Sayfa1" } else { &safe_name };
        static PRINT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = PRINT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = dir.join(format!("{}_print_{}_{}.html", base, std::process::id(), seq));
        let s_idx = self.wb.active_sheet;
        match anvilgrid_io::export_excel_print(&self.wb, s_idx, &path, &opts) {
            Ok(rows) => {
                if !cfg!(test) {
                    if let Err(e) = crate::win_icon::open_shell_target(&path.to_string_lossy()) {
                        self.status_message = format!(
                            "Yazdırma dosyası hazırlandı ancak yazıcı/tarayıcı başlatılamadı: {}",
                            e
                        );
                        return Some(path);
                    }
                }
                self.status_message = format!(
                    "Yazdırma hazırlandı ({} satır · {}) — Yazdır penceresi açıldı",
                    rows, self.print_dialog.selected_printer
                );
                Some(path)
            }
            Err(e) => {
                self.status_message = format!("Yazdırma hatası: {}", e);
                None
            }
        }
    }

    /// Aktif sayfayı veya Yazdır penceresi seçimini doğrudan gerçek `.pdf` dosyası olarak dışa aktarır.
    pub fn export_pdf_report_dialog(&mut self, use_print_dialog_filters: bool) {
        let safe_sheet: String = self
            .wb
            .active_sheet()
            .name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' || c == ' ' { c } else { '_' })
            .collect();
        let base = if safe_sheet.trim().is_empty() { "Sayfa1" } else { safe_sheet.trim() };
        let default_name = format!("{}.pdf", base);
        let Some(mut path) = rfd::FileDialog::new()
            .set_title("PDF Olarak Dışa Aktar")
            .set_file_name(&default_name)
            .add_filter("PDF Belgesi (*.pdf)", &["pdf"])
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("pdf");
        }
        let t0 = Instant::now();
        let s_idx = self.wb.active_sheet;
        let opts = if use_print_dialog_filters {
            self.build_excel_print_options(false)
        } else {
            let ps = &self.wb.sheets[s_idx].page_setup;
            anvilgrid_io::html_export::ExcelPrintOptions {
                scope: anvilgrid_io::html_export::ExcelPrintScope::ActiveSheet,
                scaling: if ps.fit_to_width {
                    anvilgrid_io::html_export::ExcelPrintScaling::FitAllColumnsOnePage
                } else {
                    anvilgrid_io::html_export::ExcelPrintScaling::NoScaling
                },
                visible_only: true,
                print_gridlines: ps.print_gridlines,
                ..Default::default()
            }
        };
        match anvilgrid_io::export_excel_pdf(&self.wb, s_idx, &path, &opts) {
            Ok(rows) => {
                self.last_exported_pdf_path = Some(path.clone());
                self.status_message = format!(
                    "PDF dışa aktarıldı ({} satır, {} ms): {}",
                    rows,
                    t0.elapsed().as_millis(),
                    path.file_name().and_then(|s| s.to_str()).unwrap_or("rapor.pdf")
                );
            }
            Err(e) => {
                self.status_message = format!("PDF dışa aktarma hatası: {}", e);
            }
        }
    }

    /// Aktif sayfayı yazdırılabilir / PDF'e dönüştürülebilir HTML5 raporu olarak dışa aktarır.
    /// `use_print_dialog_filters == false` iken (Dosya menüsü / Komut Paleti) eski Yazdır filtresini sızdırmaz!
    pub fn export_html_report_dialog(&mut self, use_print_dialog_filters: bool) {
        let safe_sheet: String = self
            .wb
            .active_sheet()
            .name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' || c == ' ' { c } else { '_' })
            .collect();
        let base = if safe_sheet.trim().is_empty() { "Sayfa1" } else { safe_sheet.trim() };
        let default_name = format!("{}_rapor.html", base);
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("Yazdırılabilir HTML Raporu (*.html)", &["html"])
            .save_file()
        else {
            return;
        };
        let t0 = Instant::now();
        let s_idx = self.wb.active_sheet;
        let opts = if use_print_dialog_filters {
            self.build_excel_print_options(false)
        } else {
            let ps = &self.wb.sheets[s_idx].page_setup;
            anvilgrid_io::html_export::ExcelPrintOptions {
                scope: anvilgrid_io::html_export::ExcelPrintScope::ActiveSheet,
                scaling: if ps.fit_to_width {
                    anvilgrid_io::html_export::ExcelPrintScaling::FitAllColumnsOnePage
                } else {
                    anvilgrid_io::html_export::ExcelPrintScaling::NoScaling
                },
                visible_only: true,
                print_gridlines: ps.print_gridlines,
                ..Default::default()
            }
        };
        match anvilgrid_io::export_excel_print(&self.wb, s_idx, &path, &opts) {
            Ok(rows) => {
                if !cfg!(test) {
                    let _ = crate::win_icon::open_shell_target(&path.to_string_lossy());
                }
                self.status_message = format!(
                    "HTML Rapor oluşturuldu: {} ({} satır, {} ms) — tarayıcıdan Yazdır / PDF Kaydet yapabilirsiniz",
                    path.file_name().and_then(|s| s.to_str()).unwrap_or(""),
                    rows,
                    t0.elapsed().as_millis()
                );
            }
            Err(e) => {
                self.status_message = format!("HTML rapor hatası: {}", e);
            }
        }
    }

    /// Grafik ekleme penceresini aktif sütunlara akıllı varsayılanlarla açar.
    pub fn open_chart_dialog_preset(&mut self, kind: ChartKind) {
        let sheet = self.wb.active_sheet();
        let cc = sheet.col_count().max(1);
        let (_, _, c0, c1) = self.selection.normalized();
        let mut lbl_c = c0.min(cc - 1);
        let mut val_c = if c1 > c0 { c1.min(cc - 1) } else { (c0 + 1).min(cc - 1) };

        // Eğer tek sütun seçiliyse ilk metin sütununu etiket, ilk sayısal sütunu değer olarak tahmin et
        if c0 == c1 && sheet.row_count > 1 {
            let probe_r = 1.min(sheet.row_count - 1);
            if let Some(tc) = (0..cc).find(|&c| {
                !sheet.columns[c].is_cell_empty(probe_r) && sheet.columns[c].get_numeric(probe_r).is_none()
            }) {
                lbl_c = tc;
            }
            if let Some(nc) = (0..cc).rev().find(|&c| sheet.columns[c].get_numeric(probe_r).is_some()) {
                val_c = nc;
            }
        }
        let mut val_hdr = String::new();
        if sheet.row_count > 0 && val_c < sheet.col_count() {
            sheet.format_cell_into(0, val_c, &self.wb.string_pool, &self.wb.style_table, &mut val_hdr);
        }
        self.chart_dialog.kind = kind;
        self.chart_dialog.label_col = lbl_c;
        self.chart_dialog.value_col = val_c;
        self.chart_dialog.title = if val_hdr.trim().is_empty() {
            kind.label().to_string()
        } else {
            format!("{} — {}", val_hdr.trim(), kind.label())
        };
        self.chart_dialog.open = true;
    }

    /// Özet Tablo (Pivot) penceresini akıllı varsayılan sütunlarla açar.
    pub fn open_pivot_dialog(&mut self) {
        let sheet = self.wb.active_sheet();
        let cc = sheet.col_count().max(1);
        let probe_r = 1.min(sheet.row_count.saturating_sub(1));
        let first_text = (0..cc)
            .find(|&c| sheet.row_count > 1 && sheet.columns[c].get_numeric(probe_r).is_none())
            .unwrap_or(0);
        let last_num = (0..cc)
            .rev()
            .find(|&c| sheet.row_count > 1 && sheet.columns[c].get_numeric(probe_r).is_some())
            .unwrap_or((first_text + 1).min(cc - 1));
        self.pivot_dialog.row_col = first_text;
        self.pivot_dialog.col_col = (first_text + 1).min(cc - 1);
        self.pivot_dialog.val_col = last_num;
        self.pivot_dialog.open = true;
    }

    /// Etkileşimli Pivot Alan Listesi yan panelini açar / kapatır (henüz pivot yoksa aktif sayfadan oluşturur).
    pub fn open_or_toggle_pivot_panel(&mut self) {
        if self.pivot_panel_open {
            self.pivot_panel_open = false;
            return;
        }
        let valid_existing = self
            .active_pivot
            .as_ref()
            .map(|cfg| {
                cfg.spec.source_sheet < self.wb.sheets.len()
                    && cfg.target_sheet < self.wb.sheets.len()
                    && cfg.spec.source_sheet != cfg.target_sheet
            })
            .unwrap_or(false);
        if valid_existing {
            self.pivot_panel_open = true;
            return;
        }
        let s_idx = self.wb.active_sheet;
        let sheet = &self.wb.sheets[s_idx];
        let cc = sheet.col_count().max(1);
        let probe_r = 1.min(sheet.row_count.saturating_sub(1));
        let first_text = (0..cc)
            .find(|&c| sheet.row_count > 1 && sheet.columns[c].get_numeric(probe_r).is_none())
            .unwrap_or(0);
        let last_num = (0..cc)
            .rev()
            .find(|&c| sheet.row_count > 1 && sheet.columns[c].get_numeric(probe_r).is_some())
            .unwrap_or((first_text + 1).min(cc - 1));
        let spec = anvilgrid_core::PivotSpec {
            source_sheet: s_idx,
            row_col: first_text,
            col_col: None,
            val_col: last_num,
            agg: PivotAgg::Sum,
            has_header: true,
        };
        match anvilgrid_core::create_pivot_sheet(&mut self.wb, &spec) {
            Ok(target_sheet) => {
                self.active_pivot = Some(ActivePivotConfig {
                    spec,
                    target_sheet,
                    filter_col: None,
                    filter_value: None,
                });
                self.pivot_panel_open = true;
                self.scroll_x = 0.0;
                self.scroll_y = 0.0;
                self.selection = Selection::default();
                self.sync_formula_bar_from_selection();
                self.status_message = format!(
                    "Pivot Alan Listesi açıldı: '{}'",
                    self.wb.sheets[target_sheet].name
                );
            }
            Err(e) => {
                self.status_message = format!("Pivot oluşturulamadı: {}", e);
            }
        }
    }

    /// Aktif Pivot yapılandırmasına göre hedef özet sayfasını anında yeniden hesaplar
    /// (koruma denetimli, tek adımda `Ctrl+Z` geri alınabilir ve çapraz formülleri tazeler).
    pub fn recalculate_active_pivot(&mut self) -> Result<(), String> {
        let Some(cfg) = self.active_pivot.clone() else {
            return Err("Aktif özet tablo bulunamadı".to_string());
        };
        if cfg.target_sheet >= self.wb.sheets.len() {
            return Err("Hedef özet sayfası bulunamadı".to_string());
        }
        if self.wb.sheets[cfg.target_sheet].protected {
            let msg =
                "Hedef özet tablo sayfası korumalı! Yenilemek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            self.status_message = msg.clone();
            return Err(msg);
        }
        let prev_sheet = Box::new(self.wb.sheets[cfg.target_sheet].clone());
        let prev_all_formulas = self.wb.snapshot_all_formulas();
        let prev_defined_names = self.wb.defined_names.clone();
        let filter = cfg
            .filter_col
            .zip(cfg.filter_value.as_deref())
            .filter(|(_, v)| !v.is_empty() && *v != "(Tümü)");
        anvilgrid_core::rebuild_pivot_sheet(&mut self.wb, cfg.target_sheet, &cfg.spec, filter)?;
        self.chart_series_cache
            .retain(|&(si, _), _| si != cfg.target_sheet);
        self.wb.bump_formula_version();
        self.recalc_if_needed();
        let after_sheet = Box::new(self.wb.sheets[cfg.target_sheet].clone());
        let after_all_formulas = self.wb.snapshot_all_formulas();
        let after_defined_names = self.wb.defined_names.clone();
        self.wb
            .undo_stack
            .push(anvilgrid_core::UndoAction::ReplaceSheetSnapshot {
                sheet_idx: cfg.target_sheet,
                prev_sheet,
                after_sheet,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
            });
        self.wb.undo_stack.set_last_label("Özet Tablo Yenile");
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.status_message = format!(
            "Özet Tablo güncellendi: '{}'",
            self.wb.sheets[cfg.target_sheet].name
        );
        Ok(())
    }

    /// Özel Sayı Biçimi Oluşturucu modalını aktif hücrenin biçimiyle açar.
    pub fn open_custom_numfmt_dialog(&mut self) {
        let cur = self.active_cell_style();
        self.custom_numfmt_dialog.format_code = match cur.num_fmt {
            anvilgrid_core::NumberFormat::Custom(code) if !code.trim().is_empty() => code,
            anvilgrid_core::NumberFormat::CurrencyUsd => "\"$\"#,##0.00".to_string(),
            anvilgrid_core::NumberFormat::Percent => "0.0%".to_string(),
            anvilgrid_core::NumberFormat::DateTr => "dd.mm.yyyy".to_string(),
            anvilgrid_core::NumberFormat::DateIso => "yyyy-mm-dd".to_string(),
            _ => "#,##0.00 \"₺\"".to_string(),
        };
        self.custom_numfmt_dialog.open = true;
    }

    /// Özel sayı biçim kodunu seçili hücrelere (Undo destekli) uygular.
    pub fn apply_custom_numfmt(&mut self, code: String) {
        let trimmed = code.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.apply_style_to_selection(|st| {
            st.num_fmt = anvilgrid_core::NumberFormat::Custom(trimmed.clone());
        });
        self.status_message = format!("Özel sayı biçimi uygulandı: {}", trimmed);
    }

    /// 12 adet profesyonel adlandırılmış hücre stili galerisi (`Giriş → Hücre Stilleri`).
    pub fn named_cell_styles() -> Vec<NamedCellStylePreset> {
        use anvilgrid_core::CellBorders;
        vec![
            NamedCellStylePreset {
                name: "Normal",
                style: CellStyle::default(),
            },
            NamedCellStylePreset {
                name: "Başlık 1",
                style: CellStyle {
                    bold: true,
                    font_size: 15,
                    font_color: Some(ColorRgb::new(31, 78, 121)),
                    borders: CellBorders {
                        bottom: BorderLine::Thick,
                        color: Some(ColorRgb::new(68, 114, 196)),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
            NamedCellStylePreset {
                name: "Başlık 2",
                style: CellStyle {
                    bold: true,
                    font_size: 13,
                    font_color: Some(ColorRgb::new(31, 78, 121)),
                    borders: CellBorders {
                        bottom: BorderLine::Medium,
                        color: Some(ColorRgb::new(142, 169, 219)),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
            NamedCellStylePreset {
                name: "Başlık 3",
                style: CellStyle {
                    bold: true,
                    font_size: 11,
                    font_color: Some(ColorRgb::new(31, 78, 121)),
                    borders: CellBorders {
                        bottom: BorderLine::Thin,
                        color: Some(ColorRgb::new(180, 198, 231)),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
            NamedCellStylePreset {
                name: "Toplam",
                style: CellStyle {
                    bold: true,
                    font_size: 11,
                    bg_color: Some(ColorRgb::new(241, 245, 249)),
                    font_color: Some(ColorRgb::new(15, 23, 42)),
                    borders: CellBorders {
                        top: BorderLine::Thin,
                        bottom: BorderLine::Double,
                        color: Some(ColorRgb::new(68, 114, 196)),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
            NamedCellStylePreset {
                name: "İyi",
                style: CellStyle {
                    bg_color: Some(ColorRgb::new(198, 239, 206)),
                    font_color: Some(ColorRgb::new(0, 97, 0)),
                    ..Default::default()
                },
            },
            NamedCellStylePreset {
                name: "Kötü",
                style: CellStyle {
                    bg_color: Some(ColorRgb::new(255, 199, 206)),
                    font_color: Some(ColorRgb::new(156, 0, 6)),
                    ..Default::default()
                },
            },
            NamedCellStylePreset {
                name: "Nötr",
                style: CellStyle {
                    bg_color: Some(ColorRgb::new(255, 235, 156)),
                    font_color: Some(ColorRgb::new(156, 101, 0)),
                    ..Default::default()
                },
            },
            NamedCellStylePreset {
                name: "Vurgu 1",
                style: CellStyle {
                    bold: true,
                    bg_color: Some(ColorRgb::new(33, 115, 70)),
                    font_color: Some(ColorRgb::new(255, 255, 255)),
                    ..Default::default()
                },
            },
            NamedCellStylePreset {
                name: "Vurgu 2",
                style: CellStyle {
                    bold: true,
                    bg_color: Some(ColorRgb::new(37, 99, 235)),
                    font_color: Some(ColorRgb::new(255, 255, 255)),
                    ..Default::default()
                },
            },
            NamedCellStylePreset {
                name: "Not",
                style: CellStyle {
                    italic: true,
                    bg_color: Some(ColorRgb::new(255, 255, 204)),
                    font_color: Some(ColorRgb::new(51, 51, 51)),
                    borders: CellBorders::all(BorderLine::Thin, Some(ColorRgb::new(178, 178, 178))),
                    ..Default::default()
                },
            },
            NamedCellStylePreset {
                name: "Giriş",
                style: CellStyle {
                    bg_color: Some(ColorRgb::new(255, 204, 153)),
                    font_color: Some(ColorRgb::new(63, 63, 118)),
                    borders: CellBorders::all(BorderLine::Thin, Some(ColorRgb::new(127, 127, 127))),
                    ..Default::default()
                },
            },
        ]
    }

    /// Adlandırılmış hücre stilini seçili aralığa (Undo destekli) uygular.
    pub fn apply_named_cell_style(&mut self, style_name: &str) -> bool {
        let presets = Self::named_cell_styles();
        if let Some(p) = presets.into_iter().find(|p| p.name == style_name) {
            let st_clone = p.style;
            self.apply_style_to_selection(|st| *st = st_clone.clone());
            self.status_message = format!("Hücre stili uygulandı: {}", p.name);
            true
        } else {
            false
        }
    }

    /// Aktif seçimi sayfanın Yazdırma Alanı (`print_area`) olarak belirler.
    pub fn set_print_area_from_selection(&mut self) {
        let s_idx = self.wb.active_sheet;
        let (r0, r1, c0, c1) = self.selection.normalized();
        let pr0 = self.wb.sheets[s_idx].visual_to_physical_row(r0);
        let pr1 = self.wb.sheets[s_idx].visual_to_physical_row(r1);
        let (ra, rb) = (pr0.min(pr1) as u32, pr0.max(pr1) as u32);
        let (ca, cb) = (c0.min(c1) as u32, c0.max(c1) as u32);
        self.wb.sheets[s_idx].set_print_area(Some((ra, ca, rb, cb)));
        self.wb.dirty = true;
        self.status_message = format!(
            "Yazdırma alanı belirlendi: {}{}:{}{}",
            col_index_to_letters(ca as usize),
            ra + 1,
            col_index_to_letters(cb as usize),
            rb + 1
        );
    }

    /// Sayfanın özel Yazdırma Alanını temizler.
    pub fn clear_print_area(&mut self) {
        let s_idx = self.wb.active_sheet;
        self.wb.sheets[s_idx].set_print_area(None);
        self.wb.dirty = true;
        self.status_message = "Yazdırma alanı temizlendi".to_string();
    }

    /// Aktif hücre konumunda manuel yatay/dikey sayfa sonunu açar veya kaldırır.
    pub fn toggle_manual_page_break_at_active_cell(&mut self) {
        let s_idx = self.wb.active_sheet;
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
        let (row_res, col_res) = self.wb.sheets[s_idx].toggle_manual_page_break(pr as u32, col as u32);
        if row_res.is_none() && col_res.is_none() {
            self.status_message = "A1 hücresine sayfa sonu eklenemez — başka bir hücre seçin".to_string();
            return;
        }
        self.wb.dirty = true;
        let added = row_res == Some(true) || col_res == Some(true);
        self.status_message = if added {
            format!(
                "Manuel sayfa sonu eklendi ({}{})",
                col_index_to_letters(col),
                pr + 1
            )
        } else {
            format!(
                "Manuel sayfa sonu kaldırıldı ({}{})",
                col_index_to_letters(col),
                pr + 1
            )
        };
    }

    pub fn copy_selection_to_clipboard(&mut self) {
        const MAX_INTERNAL_CLIP_CELLS: usize = 1_000_000;
        const MAX_OS_TSV_CELLS: usize = 50_000;
        let (r0, r1, c0, c1) = self.selection.normalized();
        let sheet = self.wb.active_sheet();
        let vis_total = sheet.filter.visible_row_count(sheet.row_count);
        let end_c = c1.min(sheet.col_count().saturating_sub(1));
        let end_r = r1.min(vis_total.saturating_sub(1));
        if r0 > end_r || c0 > end_c {
            return;
        }
        let copied_cols = end_c.saturating_sub(c0) + 1;
        let requested_rows = end_r.saturating_sub(r0) + 1;
        let requested_cells = requested_rows.saturating_mul(copied_cols);

        // 1.000.000 hücre kapasitesi aşılırsa formülleri sessizce düşürme: kullanıcıya açık onay penceresi göster!
        if requested_cells > MAX_INTERNAL_CLIP_CELLS {
            self.large_copy_warning = Some(LargeCopyWarningState {
                total_cells: requested_cells,
                rows: requested_rows,
                cols: copied_cols,
            });
            self.status_message = format!(
                "Büyük Kopyalama Uyarısı: {} hücre (1.000.000 sınırı aşıldı)",
                requested_cells
            );
            return;
        }

        let build_os_tsv = requested_cells <= MAX_OS_TSV_CELLS;
        let mut out = if build_os_tsv {
            String::with_capacity(requested_cells.min(4_096) * 8)
        } else {
            String::new()
        };
        let mut cell_buf = String::with_capacity(64);
        let mut internal_cells = Vec::with_capacity(requested_cells);
        let mut bridge_rows: Vec<Vec<String>> = Vec::new();
        let mut copied_rows = 0usize;
        let mut first_pr = None;
        let mut last_pr = None;
        let mut row_phys_origins: Vec<usize> = Vec::with_capacity(requested_rows);
        let mut row_heights: Vec<Option<f32>> = Vec::with_capacity(requested_rows);
        let col_widths: Vec<Option<f32>> = (c0..=end_c)
            .map(|c| {
                sheet
                    .col_widths
                    .get(c)
                    .copied()
                    .filter(|&w| (w - anvilgrid_core::DEFAULT_COL_WIDTH).abs() > 0.1)
            })
            .collect();

        for vr in r0..=end_r {
            let Some(pr) = sheet.filter.physical_row(vr) else {
                continue;
            };
            if first_pr.is_none() {
                first_pr = Some(pr);
            }
            last_pr = Some(pr);
            row_phys_origins.push(pr);
            row_heights.push(sheet.row_heights.get(&(pr as u32)).copied());
            copied_rows += 1;
            let collect_bridge = bridge_rows.len() < 500;
            let mut b_row = if collect_bridge {
                Vec::with_capacity(copied_cols.min(50))
            } else {
                Vec::new()
            };
            for c in c0..=end_c {
                if build_os_tsv || (collect_bridge && b_row.len() < 50) {
                    sheet.format_cell_into(
                        pr,
                        c,
                        &self.wb.string_pool,
                        &self.wb.style_table,
                        &mut cell_buf,
                    );
                }
                if build_os_tsv {
                    if c > c0 {
                        out.push('\t');
                    }
                    if cell_buf.contains('\n')
                        || cell_buf.contains('\r')
                        || cell_buf.contains('\t')
                        || cell_buf.contains('"')
                    {
                        out.push('"');
                        for ch in cell_buf.chars() {
                            if ch == '"' {
                                out.push_str("\"\"");
                            } else {
                                out.push(ch);
                            }
                        }
                        out.push('"');
                    } else {
                        out.push_str(&cell_buf);
                    }
                }
                if collect_bridge && b_row.len() < 50 {
                    b_row.push(cell_buf.clone());
                }
                internal_cells.push((
                    sheet.get_cell(pr, c, &self.wb.string_pool),
                    sheet.formulas.get(&(pr as u32, c as u32)).cloned(),
                    sheet.get_style_id(pr, c),
                ));
            }
            if collect_bridge {
                bridge_rows.push(b_row);
            }
            if build_os_tsv && vr < end_r {
                out.push('\n');
            }
        }

        // > 50.000 hücrede dev çok-MB OS TSV dizesi kurup RAM'i şişirme; hafif işaretçi (sentinel) kullan!
        if !build_os_tsv {
            out = format!(
                "[AnvilGrid Dahili Pano: {}×{} hücre]",
                copied_rows, copied_cols
            );
        }

        // Kopyalanan seçim içine tamamen sığan birleştirilmiş aralıkları göreli koordinatla kaydet
        let mut merged_ranges: Vec<(usize, usize, usize, usize)> = Vec::new();
        if !sheet.merged_ranges.is_empty() && !row_phys_origins.is_empty() {
            let mut phys_to_rel: std::collections::HashMap<usize, usize> =
                std::collections::HashMap::with_capacity(row_phys_origins.len());
            for (rel_r, &pr) in row_phys_origins.iter().enumerate() {
                phys_to_rel.insert(pr, rel_r);
            }
            for &(mr0, mc0, mr1, mc1) in &sheet.merged_ranges {
                let (mr0, mc0, mr1, mc1) = (mr0 as usize, mc0 as usize, mr1 as usize, mc1 as usize);
                if mc0 >= c0 && mc1 <= end_c {
                    if let (Some(&rel_r0), Some(&rel_r1)) =
                        (phys_to_rel.get(&mr0), phys_to_rel.get(&mr1))
                    {
                        if rel_r1.saturating_sub(rel_r0) == mr1.saturating_sub(mr0) {
                            merged_ranges.push((rel_r0, mc0 - c0, rel_r1, mc1 - c0));
                        }
                    }
                }
            }
        }

        self.cut_source_range = None;
        if copied_rows > 0 && copied_cols > 0 && internal_cells.len() == copied_rows * copied_cols {
            self.internal_clipboard = Some(InternalClipboard {
                rows: copied_rows,
                cols: copied_cols,
                cells: internal_cells,
                plain_text: out.clone(),
                origin: (first_pr.unwrap_or(r0), c0),
                row_phys_origins,
                merged_ranges,
                row_heights,
                col_widths,
            });
        }
        // Cross-Suite Canlı Tablo Köprüsü (arka plan iş parçacığında — UI thread'i ASLA bloklamaz!)
        if !bridge_rows.is_empty() {
            let pr_start = first_pr.unwrap_or(r0);
            let pr_end = last_pr.unwrap_or(pr_start);
            let range_a1 = format!(
                "{}{}:{}{}",
                col_index_to_letters(c0),
                pr_start + 1,
                col_index_to_letters(end_c),
                pr_end + 1
            );
            let snapshot = BridgeTableSnapshot {
                source_path: self
                    .wb
                    .file_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string()),
                sheet_name: sheet.name.clone(),
                range_a1,
                rows: bridge_rows,
                updated_at: current_utc_iso_timestamp(),
            };
            if let Some(bridge_path) = bridge_snapshot_path() {
                if cfg!(test) {
                    let _ = write_bridge_table_snapshot_to(&bridge_path, &snapshot);
                } else {
                    std::thread::spawn(move || {
                        let _ = write_bridge_table_snapshot_to(&bridge_path, &snapshot);
                    });
                }
            }
        }
        let cf_html = if build_os_tsv
            && copied_rows > 0
            && copied_cols > 0
            && copied_rows.saturating_mul(copied_cols) <= crate::rich_clipboard::MAX_CF_HTML_COPY_CELLS
        {
            let clip_ref = self.internal_clipboard.as_ref();
            clip_ref.and_then(|c| {
                crate::rich_clipboard::build_cf_html_clipboard_payload(
                    &self.wb,
                    self.wb.active_sheet,
                    &c.row_phys_origins,
                    c0,
                    end_c,
                    &c.merged_ranges,
                    &c.row_heights,
                    &c.col_widths,
                )
            })
        } else {
            None
        };
        if cfg!(test) {
            self.status_message = format!(
                "{} satır × {} sütun panoya kopyalandı",
                copied_rows,
                copied_cols
            );
        } else if crate::rich_clipboard::write_text_and_html_to_os_clipboard(&out, cf_html.as_deref()) {
            self.status_message = format!(
                "{} satır × {} sütun panoya kopyalandı",
                copied_rows,
                copied_cols
            );
        } else {
            self.status_message = format!(
                "{} satır × {} sütun uygulama panosuna kopyalandı",
                copied_rows,
                copied_cols
            );
        }
    }

    /// 1.000.000 hücre sınırı aşıldığında kullanıcının açık onayıyla yalnızca değerleri panoya kopyalar.
    pub fn copy_selection_values_only_fallback(&mut self) {
        self.large_copy_warning = None;
        let (r0, r1, c0, c1) = self.selection.normalized();
        let sheet = self.wb.active_sheet();
        let vis_total = sheet.filter.visible_row_count(sheet.row_count);
        let end_c = c1.min(sheet.col_count().saturating_sub(1));
        let copied_cols = end_c.saturating_sub(c0) + 1;
        let max_rows = (1_000_000 / copied_cols.max(1)).max(1);
        let end_r = r1
            .min(vis_total.saturating_sub(1))
            .min(r0 + max_rows.saturating_sub(1));
        let mut cells = Vec::with_capacity((end_r.saturating_sub(r0) + 1) * copied_cols);
        let mut row_phys_origins = Vec::new();
        let mut copied_rows = 0usize;
        for vr in r0..=end_r {
            let Some(pr) = sheet.filter.physical_row(vr) else {
                continue;
            };
            row_phys_origins.push(pr);
            copied_rows += 1;
            for c in c0..=end_c {
                cells.push((sheet.get_cell(pr, c, &self.wb.string_pool), None, 0));
            }
        }
        let sentinel = format!(
            "[AnvilGrid Değer Panosu: {}×{} hücre]",
            copied_rows, copied_cols
        );
        self.cut_source_range = None;
        self.internal_clipboard = Some(InternalClipboard {
            rows: copied_rows,
            cols: copied_cols,
            cells,
            plain_text: sentinel.clone(),
            origin: (row_phys_origins.first().copied().unwrap_or(r0), c0),
            row_phys_origins,
            merged_ranges: Vec::new(),
            row_heights: vec![None; copied_rows],
            col_widths: vec![None; copied_cols],
        });
        if !cfg!(test) {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(sentinel);
            }
        }
        self.status_message = format!(
            "Yalnızca değerler kopyalandı ({} satır × {} sütun)",
            copied_rows, copied_cols
        );
    }

    /// Kopyalanmış göreli birleştirilmiş aralıkları hedef koordinatlara çakışma temizleyerek uygular.
    fn apply_pasted_merges(
        &mut self,
        s_idx: usize,
        start_vr: usize,
        start_c: usize,
        merged_ranges: &[(usize, usize, usize, usize)],
        transpose: bool,
    ) {
        if merged_ranges.is_empty() {
            return;
        }
        let sh = &mut self.wb.sheets[s_idx];
        let mut added = false;
        for &(rel_r0, rel_c0, rel_r1, rel_c1) in merged_ranges {
            let (dr0, dc0, dr1, dc1) = if transpose {
                (rel_c0, rel_r0, rel_c1, rel_r1)
            } else {
                (rel_r0, rel_c0, rel_r1, rel_c1)
            };
            let pr0 = sh.visual_to_physical_row(start_vr + dr0);
            let pr1 = sh.visual_to_physical_row(start_vr + dr1);
            let (tr0, tr1) = (pr0.min(pr1) as u32, pr0.max(pr1) as u32);
            let (tc0, tc1) = ((start_c + dc0) as u32, (start_c + dc1) as u32);
            if tr0 == tr1 && tc0 == tc1 {
                continue;
            }
            // Hedef aralıkla kesişen eski birleştirmeleri temizle
            sh.merged_ranges.retain(|&(mr0, mc0, mr1, mc1)| {
                mr1 < tr0 || mr0 > tr1 || mc1 < tc0 || mc0 > tc1
            });
            sh.merged_ranges.push((tr0, tc0, tr1, tc1));
            added = true;
        }
        if added {
            sh.sanitize_merges();
            sh.bump_layout_revision();
            self.wb.dirty = true;
        }
    }

    /// Harici bir `CF_HTML` tablosunu (Excel / Word / tarayıcı panosu) kenarlık, dolgu, yazı tipi,
    /// birleştirilmiş hücreler, sayfa koruması ve tam `Ctrl+Z` geri alma kaydıyla aktif sayfaya yapıştırır.
    pub fn paste_external_html_table(
        &mut self,
        table: &crate::rich_clipboard::ParsedHtmlTable,
        mode: PasteSpecialMode,
        transpose: bool,
    ) -> bool {
        if table.rows == 0 || table.cols == 0 || table.cells.len() != table.rows * table.cols {
            return false;
        }
        let s_idx = self.wb.active_sheet;
        let start_vr = self.selection.anchor.row;
        let start_c = self.selection.anchor.col;

        // Yalnızca Sütun Genişlikleri modu
        if mode == PasteSpecialMode::ColumnWidths {
            let mut col_changes = Vec::new();
            for (dc, w_opt) in table.col_widths.iter().enumerate() {
                if let Some(w) = *w_opt {
                    let tc = start_c + dc;
                    if tc >= crate::grid::EXCEL_MAX_COLS {
                        break;
                    }
                    let old_w = self.wb.sheets[s_idx].col_width(tc);
                    if (old_w - w).abs() > 0.1 {
                        self.wb.sheets[s_idx].set_col_width(tc, w);
                        col_changes.push((tc, old_w, w));
                    }
                }
            }
            if !col_changes.is_empty() {
                self.wb.undo_stack.push(anvilgrid_core::UndoAction::SetColWidths {
                    sheet_idx: s_idx,
                    changes: col_changes,
                });
                self.wb.dirty = true;
            }
            self.status_message = format!("Sütun genişlikleri yapıştırıldı ({} sütun)", table.cols);
            return true;
        }

        let apply_values = !matches!(mode, PasteSpecialMode::FormatsOnly);
        let apply_formats = !matches!(mode, PasteSpecialMode::ValuesOnly | PasteSpecialMode::FormulasOnly);

        // Veri Doğrulama kontrolü (değer yapıştırılırken)
        if apply_values {
            let mut violations: Vec<String> = Vec::new();
            for r in 0..table.rows {
                for c in 0..table.cols {
                    let cell = &table.cells[r * table.cols + c];
                    let (dr, dc) = if transpose { (c, r) } else { (r, c) };
                    let phys = self.wb.sheets[s_idx].visual_to_physical_row(start_vr + dr);
                    let col = start_c + dc;
                    if let Some(dv) = self.wb.sheets[s_idx].validation_for_cell(phys, col) {
                        if let Err(msg) = dv.validate(&cell.raw_text) {
                            violations.push(format!(
                                "{}{} ({})",
                                col_index_to_letters(col),
                                phys + 1,
                                msg
                            ));
                        }
                    }
                }
            }
            if !violations.is_empty() {
                let sample: Vec<&str> = violations.iter().take(3).map(|s| s.as_str()).collect();
                self.status_message = format!(
                    "Yapıştırma reddedildi — Veri Doğrulama ihlali ({} hücre): {}",
                    violations.len(),
                    sample.join("; ")
                );
                self.last_validation_error = true;
                return true;
            }
        }

        let sheet_protected = self.wb.sheets[s_idx].protected;
        let mut changes = Vec::new();
        let mut pasted = 0usize;
        let mut any_formula_changed = false;

        for r in 0..table.rows {
            for c in 0..table.cols {
                let cell = &table.cells[r * table.cols + c];
                let (dr, dc) = if transpose { (c, r) } else { (r, c) };
                let phys = self.wb.sheets[s_idx].visual_to_physical_row(start_vr + dr);
                let col = start_c + dc;
                if phys >= crate::grid::EXCEL_MAX_ROWS || col >= crate::grid::EXCEL_MAX_COLS {
                    continue;
                }
                if self.wb.is_cell_locked(s_idx, phys, col) {
                    continue;
                }

                let old_val = if self.wb.sheets[s_idx]
                    .spill_sources
                    .contains_key(&(phys as u32, col as u32))
                {
                    CellValue::Empty
                } else {
                    self.wb.sheets[s_idx].get_cell(phys, col, &self.wb.string_pool)
                };
                let old_sid = self.wb.sheets[s_idx].get_style_id(phys, col);
                let old_f = self.wb.sheets[s_idx]
                    .formulas
                    .get(&(phys as u32, col as u32))
                    .cloned();

                let (new_val, new_f) = if apply_values {
                    if cell.raw_text.trim_start().starts_with('=') {
                        let canonical = anvilgrid_formula::normalize_to_canonical_en(&cell.raw_text);
                        self.wb.sheets[s_idx].ensure_dimensions(phys + 1, col + 1);
                        self.wb.sheets[s_idx]
                            .formulas
                            .insert((phys as u32, col as u32), canonical.clone());
                        any_formula_changed = true;
                        (CellValue::Empty, Some(canonical))
                    } else {
                        let removed_f = self.wb.sheets[s_idx]
                            .formulas
                            .remove(&(phys as u32, col as u32));
                        if removed_f.is_some()
                            || self.wb.sheets[s_idx]
                                .spill_ranges
                                .contains_key(&(phys as u32, col as u32))
                        {
                            any_formula_changed = true;
                        }
                        self.wb.sheets[s_idx].clear_spill_for_anchor(
                            phys,
                            col,
                            &mut self.wb.string_pool,
                        );
                        self.wb.sheets[s_idx].set_cell_raw(
                            phys,
                            col,
                            cell.value.clone(),
                            &mut self.wb.string_pool,
                        );
                        (cell.value.clone(), None)
                    }
                } else {
                    (old_val.clone(), old_f.clone())
                };

                let new_sid = if apply_formats && cell.has_explicit_style {
                    let mut st = cell.style.clone();
                    if sheet_protected {
                        st.locked = self.wb.style_table.get(old_sid).locked;
                    }
                    let sid = self.wb.style_table.intern(st);
                    self.wb.sheets[s_idx].set_style_id(phys, col, sid);
                    sid
                } else {
                    old_sid
                };

                if (old_val != new_val || old_sid != new_sid || old_f != new_f)
                    && changes.len() < 1_000_000
                {
                    changes.push((phys, col, old_val, new_val, old_sid, new_sid, old_f, new_f));
                }
                pasted += 1;
            }
        }

        if apply_formats && !table.merged_ranges.is_empty() && !sheet_protected {
            self.apply_pasted_merges(s_idx, start_vr, start_c, &table.merged_ranges, transpose);
        }
        if mode == PasteSpecialMode::AllWithSourceSizes {
            for (dc, w_opt) in table.col_widths.iter().enumerate() {
                if let Some(w) = *w_opt {
                    let tc = start_c + dc;
                    if tc < crate::grid::EXCEL_MAX_COLS {
                        self.wb.sheets[s_idx].set_col_width(tc, w);
                    }
                }
            }
            for (dr, h_opt) in table.row_heights.iter().enumerate() {
                if let Some(h) = *h_opt {
                    let pr = self.wb.sheets[s_idx].visual_to_physical_row(start_vr + dr);
                    if pr < crate::grid::EXCEL_MAX_ROWS {
                        self.wb.sheets[s_idx].row_heights.insert(pr as u32, h);
                    }
                }
            }
            self.wb.sheets[s_idx].bump_layout_revision();
        }

        if !changes.is_empty() {
            if any_formula_changed {
                self.wb.bump_formula_version();
            }
            self.recalc_if_needed();
            if any_formula_changed {
                for ch in &mut changes {
                    if ch.7.is_some() {
                        ch.3 = self.wb.sheets[s_idx].get_cell(ch.0, ch.1, &self.wb.string_pool);
                    }
                }
            }
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes,
                });
            self.wb.undo_stack.set_last_label("Yapıştır (Zengin Biçim)");
            self.wb.dirty = true;
        }
        self.wb.sheets[s_idx].finalize_dimensions();
        if self.wb.sheets[s_idx].filter.has_active_rules() {
            self.wb.recompute_filter(s_idx);
        }
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.status_message = format!("{} hücre (biçimli) yapıştırıldı", pasted);
        true
    }

    /// Özel Yapıştır (`Özel Yapıştır...`): Tümü / Değerler / Formüller / Biçimler / Kaynak Ölçüleriyle Yapıştır / Sütun Genişlikleri + Devrik Dönüşüm.
    /// Sayfa koruması (`is_cell_locked`), göreli formül kaydırması, birleştirilmiş hücreler ve tam `Ctrl+Z` destekli!
    pub fn paste_special(&mut self, mode: PasteSpecialMode, transpose: bool) {
        // Harici OS panosu (Excel / Word / tarayıcı) güncellendiyse CF_HTML tablosunu Özel Yapıştır moduyla uygula!
        let os_text_now = if cfg!(test) {
            String::new()
        } else {
            arboard::Clipboard::new()
                .ok()
                .and_then(|mut cb| cb.get_text().ok())
                .unwrap_or_default()
        };
        let norm_os = os_text_now.replace("\r\n", "\n");
        let norm_os_trimmed = norm_os.trim_end_matches('\n');
        let use_internal = self
            .internal_clipboard
            .as_ref()
            .map(|c| {
                let norm_int = c.plain_text.replace("\r\n", "\n");
                cfg!(test)
                    || norm_os_trimmed.is_empty()
                    || norm_int.trim_end_matches('\n') == norm_os_trimmed
            })
            .unwrap_or(false);
        if !use_internal {
            if let Some(raw_html) = crate::rich_clipboard::read_cf_html_from_os_clipboard() {
                if let Some(table) = crate::rich_clipboard::parse_cf_html_table(&raw_html) {
                    if self.paste_external_html_table(&table, mode, transpose) {
                        return;
                    }
                }
            }
        }
        let Some(clip) = self.internal_clipboard.clone() else {
            self.paste_from_clipboard();
            return;
        };
        let s_idx = self.wb.active_sheet;
        let start_vr = self.selection.anchor.row;
        let start_c = self.selection.anchor.col;

        // Yalnızca Sütun Genişlikleri modu: hücre değerlerine/stillerine dokunmaz!
        if mode == PasteSpecialMode::ColumnWidths {
            let mut col_changes = Vec::new();
            for (dc, w_opt) in clip.col_widths.iter().enumerate() {
                if let Some(w) = *w_opt {
                    let tc = start_c + dc;
                    let old_w = self.wb.sheets[s_idx].col_width(tc);
                    if (old_w - w).abs() > 0.1 {
                        self.wb.sheets[s_idx].set_col_width(tc, w);
                        col_changes.push((tc, old_w, w));
                    }
                }
            }
            if !col_changes.is_empty() {
                self.wb.undo_stack.push(anvilgrid_core::UndoAction::SetColWidths {
                    sheet_idx: s_idx,
                    changes: col_changes,
                });
                self.wb.dirty = true;
            }
            self.status_message = format!("Sütun genişlikleri yapıştırıldı ({} sütun)", clip.cols);
            return;
        }

        // G14: Yapıştırmadan önce hedef hücrelerin Veri Doğrulama kurallarını kontrol et!
        if !matches!(mode, PasteSpecialMode::FormatsOnly) {
            let mut violations: Vec<String> = Vec::new();
            for r in 0..clip.rows {
                for c in 0..clip.cols {
                    let (val, formula, _) = &clip.cells[r * clip.cols + c];
                    let (dr, dc) = if transpose { (c, r) } else { (r, c) };
                    let vr = start_vr + dr;
                    let tc = start_c + dc;
                    let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
                    if let Some(dv) = self.wb.sheets[s_idx].validation_for_cell(pr, tc) {
                        let raw_check = match mode {
                            PasteSpecialMode::FormulasOnly
                            | PasteSpecialMode::All
                            | PasteSpecialMode::AllWithSourceSizes
                                if formula.is_some() =>
                            {
                                formula.clone().unwrap_or_default()
                            }
                            _ => cell_value_to_validation_str(val),
                        };
                        if let Err(msg) = dv.validate(&raw_check) {
                            violations.push(format!(
                                "{}{} ({})",
                                col_index_to_letters(tc),
                                pr + 1,
                                msg
                            ));
                        }
                    }
                }
            }
            if !violations.is_empty() {
                let sample: Vec<&str> = violations.iter().take(3).map(|s| s.as_str()).collect();
                self.status_message = format!(
                    "Özel Yapıştır reddedildi — Veri Doğrulama ihlali ({} hücre): {}",
                    violations.len(),
                    sample.join("; ")
                );
                self.last_validation_error = true;
                return;
            }
        }

        let mut pasted = 0usize;
        let mut changes = Vec::new();

        for r in 0..clip.rows {
            for c in 0..clip.cols {
                let (val, formula, sid) = &clip.cells[r * clip.cols + c];
                let (dr, dc) = if transpose { (c, r) } else { (r, c) };
                let vr = start_vr + dr;
                let tc = start_c + dc;
                let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
                if self.wb.is_cell_locked(s_idx, pr, tc) {
                    continue;
                }
                let old_val = if self.wb.sheets[s_idx]
                    .spill_sources
                    .contains_key(&(pr as u32, tc as u32))
                {
                    CellValue::Empty
                } else {
                    self.wb.sheets[s_idx].get_cell(pr, tc, &self.wb.string_pool)
                };
                let old_sid = self.wb.sheets[s_idx].get_style_id(pr, tc);
                let old_f = self.wb.sheets[s_idx].formulas.get(&(pr as u32, tc as u32)).cloned();
                let src_pr = clip
                    .row_phys_origins
                    .get(r)
                    .copied()
                    .unwrap_or(clip.origin.0 + r);
                let row_delta = pr as isize - src_pr as isize;
                let col_delta = tc as isize - (clip.origin.1 + c) as isize;

                let (new_val, new_sid, new_f) = match mode {
                    PasteSpecialMode::All | PasteSpecialMode::AllWithSourceSizes => {
                        self.wb.sheets[s_idx].clear_spill_for_anchor(pr, tc, &mut self.wb.string_pool);
                        let (nv, nf) = if let Some(f) = formula {
                            let shifted = anvilgrid_formula::shift_formula_references(f, row_delta, col_delta);
                            self.wb.sheets[s_idx].formulas.insert((pr as u32, tc as u32), shifted.clone());
                            self.wb.sheets[s_idx].set_cell_raw(pr, tc, val.clone(), &mut self.wb.string_pool);
                            (val.clone(), Some(shifted))
                        } else {
                            self.wb.sheets[s_idx].formulas.remove(&(pr as u32, tc as u32));
                            self.wb.sheets[s_idx].set_cell_raw(pr, tc, val.clone(), &mut self.wb.string_pool);
                            (val.clone(), None)
                        };
                        self.wb.sheets[s_idx].set_style_id(pr, tc, *sid);
                        (nv, *sid, nf)
                    }
                    PasteSpecialMode::ValuesOnly => {
                        self.wb.sheets[s_idx].clear_spill_for_anchor(pr, tc, &mut self.wb.string_pool);
                        self.wb.sheets[s_idx].formulas.remove(&(pr as u32, tc as u32));
                        self.wb.sheets[s_idx].set_cell_raw(pr, tc, val.clone(), &mut self.wb.string_pool);
                        (val.clone(), old_sid, None)
                    }
                    PasteSpecialMode::FormulasOnly => {
                        self.wb.sheets[s_idx].clear_spill_for_anchor(pr, tc, &mut self.wb.string_pool);
                        let (nv, nf) = if let Some(f) = formula {
                            let shifted = anvilgrid_formula::shift_formula_references(f, row_delta, col_delta);
                            self.wb.sheets[s_idx].formulas.insert((pr as u32, tc as u32), shifted.clone());
                            self.wb.sheets[s_idx].set_cell_raw(pr, tc, val.clone(), &mut self.wb.string_pool);
                            (val.clone(), Some(shifted))
                        } else {
                            self.wb.sheets[s_idx].formulas.remove(&(pr as u32, tc as u32));
                            self.wb.sheets[s_idx].set_cell_raw(pr, tc, val.clone(), &mut self.wb.string_pool);
                            (val.clone(), None)
                        };
                        (nv, old_sid, nf)
                    }
                    PasteSpecialMode::FormatsOnly => {
                        self.wb.sheets[s_idx].set_style_id(pr, tc, *sid);
                        (old_val.clone(), *sid, old_f.clone())
                    }
                    PasteSpecialMode::ColumnWidths => unreachable!(),
                };
                if (old_val != new_val || old_sid != new_sid || old_f != new_f)
                    && changes.len() < 1_000_000
                {
                    changes.push((pr, tc, old_val, new_val, old_sid, new_sid, old_f, new_f));
                }
                pasted += 1;
            }
        }
        if matches!(
            mode,
            PasteSpecialMode::All | PasteSpecialMode::FormatsOnly | PasteSpecialMode::AllWithSourceSizes
        ) {
            self.apply_pasted_merges(s_idx, start_vr, start_c, &clip.merged_ranges, transpose);
        }
        let mut prev_row_heights = Vec::new();
        let mut prev_col_widths = Vec::new();
        if mode == PasteSpecialMode::AllWithSourceSizes && !transpose {
            for (dr, h_opt) in clip.row_heights.iter().enumerate() {
                if let Some(h) = *h_opt {
                    let pr = self.wb.sheets[s_idx].visual_to_physical_row(start_vr + dr);
                    let old_h = self.wb.sheets[s_idx].row_heights.get(&(pr as u32)).copied();
                    prev_row_heights.push((pr, old_h));
                    self.wb.sheets[s_idx].set_row_height(pr, h);
                }
            }
            for (dc, w_opt) in clip.col_widths.iter().enumerate() {
                if let Some(w) = *w_opt {
                    let tc = start_c + dc;
                    let old_w = self.wb.sheets[s_idx].col_width(tc);
                    prev_col_widths.push((tc, old_w));
                    self.wb.sheets[s_idx].set_col_width(tc, w);
                }
            }
            self.wb.dirty = true;
        }
        self.wb.sheets[s_idx].finalize_dimensions();
        if !changes.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes,
                });
            self.wb.undo_stack.set_last_label("Özel Yapıştır");
            self.wb.dirty = true;
            self.wb.bump_formula_version();
        }
        self.recalc_if_needed();
        let (eff_rows, eff_cols) = if transpose {
            (clip.cols, clip.rows)
        } else {
            (clip.rows, clip.cols)
        };
        self.last_paste_ctx = Some(LastPasteContext {
            sheet_idx: s_idx,
            start_vr,
            start_c,
            rows: eff_rows,
            cols: eff_cols,
            mode,
            transpose,
            post_paste_rev: self.wb.undo_stack.current_rev(),
            prev_row_heights,
            prev_col_widths,
        });
        self.smart_paste_menu_open = false;
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.status_message = if mode == PasteSpecialMode::AllWithSourceSizes {
            format!("Kaynak ölçüleriyle yapıştırıldı ({} hücre)", pasted)
        } else {
            format!("Özel Yapıştır tamamlandı ({} hücre)", pasted)
        };
    }

    /// Akıllı Yapıştırma (`(Ctrl) Yapıştır ▾`): az önce yapıştırılan aralığı geri alıp yeni modla canlı yeniden uygular!
    pub fn switch_last_paste_mode(&mut self, mode: PasteSpecialMode, transpose: bool) -> bool {
        let Some(ctx) = self.last_paste_ctx.clone() else {
            return false;
        };
        if ctx.sheet_idx != self.wb.active_sheet || self.internal_clipboard.is_none() {
            self.last_paste_ctx = None;
            self.smart_paste_menu_open = false;
            return false;
        }
        if self.wb.undo_stack.current_rev() == ctx.post_paste_rev && self.wb.undo_stack.can_undo() {
            let _ = self.wb.undo();
        }
        // Önceki mod `AllWithSourceSizes` idiyse eski satır yüksekliği ve sütun genişliklerini de geri al!
        for &(pr, old_h) in &ctx.prev_row_heights {
            if let Some(h) = old_h {
                self.wb.sheets[ctx.sheet_idx].set_row_height(pr, h);
            } else {
                self.wb.sheets[ctx.sheet_idx].row_heights.remove(&(pr as u32));
                self.wb.sheets[ctx.sheet_idx].bump_layout_revision();
            }
        }
        for &(tc, old_w) in &ctx.prev_col_widths {
            self.wb.sheets[ctx.sheet_idx].set_col_width(tc, old_w);
        }
        self.selection.set_single(ctx.start_vr, ctx.start_c);
        self.paste_special(mode, transpose);
        if mode == PasteSpecialMode::ColumnWidths {
            // Sütun genişliği modunda da hapı güncelle ki kullanıcı tekrar başka moda geçebilsin!
            if let Some(clip) = &self.internal_clipboard {
                self.last_paste_ctx = Some(LastPasteContext {
                    sheet_idx: ctx.sheet_idx,
                    start_vr: ctx.start_vr,
                    start_c: ctx.start_c,
                    rows: clip.rows,
                    cols: clip.cols,
                    mode,
                    transpose,
                    post_paste_rev: self.wb.undo_stack.current_rev(),
                    prev_row_heights: Vec::new(),
                    prev_col_widths: Vec::new(),
                });
            }
        }
        true
    }

    pub fn hide_selected_rows(&mut self) {
        let vis_rows = self.selected_visual_rows();
        let s_idx = self.wb.active_sheet;
        let mut count = 0usize;
        for vr in vis_rows {
            if let Some(pr) = self.wb.sheets[s_idx].filter.physical_row(vr) {
                if self.wb.sheets[s_idx].hidden_rows.insert(pr as u32) {
                    count += 1;
                }
            }
        }
        if count > 0 {
            self.wb.dirty = true;
            anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut self.wb, s_idx);
            self.status_message = format!("{} satır gizlendi (Göster ile geri açabilirsiniz)", count);
        }
    }

    pub fn unhide_all_rows(&mut self) {
        let s_idx = self.wb.active_sheet;
        let n = self.wb.sheets[s_idx].hidden_rows.len();
        self.wb.sheets[s_idx].hidden_rows.clear();
        if n > 0 {
            self.wb.dirty = true;
            anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut self.wb, s_idx);
            self.status_message = format!("Gizli {} satır tekrar gösterildi", n);
        }
    }

    pub fn hide_selected_cols(&mut self) {
        let (_, _, c0, c1) = self.selection.normalized();
        let s_idx = self.wb.active_sheet;
        let mut count = 0usize;
        for c in c0..=c1 {
            if self.wb.sheets[s_idx].hidden_cols.insert(c) {
                count += 1;
            }
        }
        if count > 0 {
            self.wb.dirty = true;
            self.status_message = format!("{} sütun gizlendi", count);
        }
    }

    pub fn unhide_all_cols(&mut self) {
        let s_idx = self.wb.active_sheet;
        let n = self.wb.sheets[s_idx].hidden_cols.len();
        self.wb.sheets[s_idx].hidden_cols.clear();
        if n > 0 {
            self.wb.dirty = true;
            self.status_message = format!("Gizli {} sütun tekrar gösterildi", n);
        }
    }

    pub fn open_name_manager_for_selection(&mut self) {
        let (r0, r1, c0, c1) = self.selection.normalized();
        let sheet = self.wb.active_sheet();
        let pr0 = sheet.visual_to_physical_row(r0);
        let pr1 = sheet.visual_to_physical_row(r1);
        let sname = anvilgrid_formula::format_sheet_prefix(&sheet.name);
        self.name_manager_dialog.new_name.clear();
        self.name_manager_dialog.error_msg.clear();
        self.name_manager_dialog.new_ref = if pr0 == pr1 && c0 == c1 {
            format!("{sname}!${}${}", col_index_to_letters(c0), pr0 + 1)
        } else {
            format!(
                "{sname}!${}${}:${}${}",
                col_index_to_letters(c0),
                pr0 + 1,
                col_index_to_letters(c1),
                pr1 + 1
            )
        };
        self.name_manager_dialog.open = true;
    }

    /// `Ctrl+E` / `Veri → Hızlı Doldurma`: aktif sütunu sol sütunlarla örüntü çıkararak doldurur
    /// (koruma denetimli, Undo destekli ve bağımlı formülleri/filtreleri tazeler).
    pub fn run_flash_fill(&mut self) {
        let s_idx = self.wb.active_sheet;
        let col = self.selection.anchor.col;
        match flash_fill_column(&mut self.wb, s_idx, col) {
            Ok(n) => {
                if n > 0 {
                    self.wb.bump_formula_version();
                    self.recalc_if_needed();
                    if self.wb.sheets[s_idx].filter.has_active_rules() {
                        self.wb.recompute_filter(s_idx);
                    }
                    self.stats_dirty = true;
                }
                self.sync_formula_bar_from_selection();
                self.status_message = format!("Hızlı Doldurma tamamlandı: {} hücre dolduruldu", n);
            }
            Err(e) => {
                self.status_message = format!("Hızlı Doldurma: {}", e);
            }
        }
    }

    /// Hücredeki köprüyü açar (harici URL -> tarayıcı, dahili `#Sayfa2!A1` -> o hücreye atlar).
    pub fn open_hyperlink(&mut self, phys_row: usize, col: usize) {
        let s_idx = self.wb.active_sheet;
        let Some(target) = self.wb.sheets[s_idx]
            .hyperlinks
            .get(&(phys_row as u32, col as u32))
            .cloned()
        else {
            return;
        };
        if let Some(loc) = target.strip_prefix('#') {
            if let Some((sname, cell_part)) = loc.split_once('!') {
                let clean_s = sname.trim_matches('\'');
                if let Some(ti) = self
                    .wb
                    .sheets
                    .iter()
                    .position(|s| s.name.eq_ignore_ascii_case(clean_s))
                {
                    self.wb.active_sheet = ti;
                }
                if let Some((r, c)) = parse_a1_ref(cell_part) {
                    self.selection.set_single(r, c);
                    self.scroll_y = (r as f64 * 22.0 * self.zoom as f64 - 120.0).max(0.0);
                    self.sync_formula_bar_from_selection();
                    self.status_message = format!("Köprüye gidildi: {}", loc);
                    return;
                }
            } else if let Some((r, c)) = parse_a1_ref(loc) {
                self.selection.set_single(r, c);
                self.scroll_y = (r as f64 * 22.0 * self.zoom as f64 - 120.0).max(0.0);
                self.sync_formula_bar_from_selection();
                self.status_message = format!("Köprüye gidildi: {}", loc);
                return;
            }
        }
        // [C5] Güvenlik: asla `cmd /C start` kullanma (komut enjeksiyonu ve `&` sorgu parametresi kırılması)!
        // Yalnızca güvenli http/https/mailto şemalarını kabuk yorumlaması olmadan `rundll32 url.dll` ile aç!
        let trimmed_target = target.trim();
        let lower = trimmed_target.to_ascii_lowercase();
        if !(lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")) {
            self.status_message = format!(
                "Güvenlik uyarısı: Yalnızca http://, https://, mailto: veya #Sayfa!A1 bağlantıları açılabilir ({})",
                trimmed_target
            );
            return;
        }
        #[cfg(target_os = "windows")]
        if !cfg!(test) {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = std::process::Command::new("rundll32.exe")
                .args(["url.dll,FileProtocolHandler", trimmed_target])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        self.status_message = format!("Köprü açıldı: {}", trimmed_target);
    }

    pub fn open_hyperlink_dialog(&mut self) {
        let s_idx = self.wb.active_sheet;
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
        self.hyperlink_dialog.phys_row = pr;
        self.hyperlink_dialog.col = col;
        self.hyperlink_dialog.url = self.wb.sheets[s_idx]
            .hyperlinks
            .get(&(pr as u32, col as u32))
            .cloned()
            .unwrap_or_else(|| "https://".to_string());
        let mut buf = String::new();
        self.wb.sheets[s_idx].format_cell_into(pr, col, &self.wb.string_pool, &self.wb.style_table, &mut buf);
        self.hyperlink_dialog.display_text = buf;
        self.hyperlink_dialog.open = true;
    }

    pub fn trace_active_precedents(&mut self) {
        let s_idx = self.wb.active_sheet;
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
        let details = anvilgrid_formula::trace_precedents_detailed(&self.wb, s_idx, pr, col);
        self.audit_arrows.clear();
        self.cross_sheet_precedents.clear();
        for d in details {
            if d.is_cross_sheet {
                self.cross_sheet_precedents.push(d);
            } else {
                let arrow = ((d.r0, d.c0), (pr, col), false);
                if !self.audit_arrows.contains(&arrow) {
                    self.audit_arrows.push(arrow);
                }
            }
        }
        let same_n = self.audit_arrows.len();
        let cross_n = self.cross_sheet_precedents.len();
        self.status_message = if same_n == 0 && cross_n == 0 {
            "Bu hücrede etkileyen formül başvurusu bulunamadı".to_string()
        } else if cross_n > 0 && same_n == 0 {
            let refs: Vec<String> = self
                .cross_sheet_precedents
                .iter()
                .take(4)
                .map(|d| d.display_ref())
                .collect();
            format!(
                "Çapraz sayfa etkileyenler ({}): {}",
                cross_n,
                refs.join(", ")
            )
        } else if cross_n > 0 {
            let refs: Vec<String> = self
                .cross_sheet_precedents
                .iter()
                .take(3)
                .map(|d| d.display_ref())
                .collect();
            format!(
                "{} aynı sayfa + {} çapraz sayfa etkileyen ({})",
                same_n,
                cross_n,
                refs.join(", ")
            )
        } else {
            format!("{} etkileyen hücre mavi oklarla gösterildi", same_n)
        };
    }

    pub fn trace_active_dependents(&mut self) {
        let s_idx = self.wb.active_sheet;
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
        let deps = anvilgrid_formula::trace_dependents(&self.wb, s_idx, pr, col);
        self.audit_arrows.clear();
        self.cross_sheet_precedents.clear();
        let mut cross_refs = Vec::new();
        for (ds, r, c) in deps {
            if ds == s_idx {
                self.audit_arrows.push(((pr, col), (r, c), true));
            } else if ds < self.wb.sheets.len() {
                cross_refs.push(anvilgrid_formula::PrecedentDetail {
                    sheet_idx: ds,
                    sheet_name: self.wb.sheets[ds].name.clone(),
                    r0: r,
                    c0: c,
                    r1: r,
                    c1: c,
                    is_cross_sheet: true,
                });
            }
        }
        self.cross_sheet_precedents = cross_refs;
        let same_n = self.audit_arrows.len();
        let cross_n = self.cross_sheet_precedents.len();
        self.status_message = if same_n == 0 && cross_n == 0 {
            "Bu hücreye bağımlı başka formül bulunamadı".to_string()
        } else if cross_n > 0 {
            let refs: Vec<String> = self
                .cross_sheet_precedents
                .iter()
                .take(4)
                .map(|d| d.display_ref())
                .collect();
            format!(
                "{} aynı sayfa + {} çapraz sayfa bağımlı ({})",
                same_n,
                cross_n,
                refs.join(", ")
            )
        } else {
            format!("{} bağımlı formül hücresi oklarla gösterildi", same_n)
        };
    }

    pub fn open_error_audit(&mut self) {
        let s_idx = self.wb.active_sheet;
        self.error_audit_dialog.errors = anvilgrid_formula::audit_sheet_errors(&self.wb, s_idx);
        self.error_audit_dialog.root_groups =
            anvilgrid_formula::audit_workbook_error_groups(&self.wb);
        self.error_audit_dialog.omitted_sum_warnings =
            anvilgrid_formula::audit_omitted_adjacent_sum_cells(&self.wb);
        self.error_audit_dialog.expanded_groups =
            vec![true; self.error_audit_dialog.root_groups.len()];
        self.error_audit_dialog.open = true;
    }

    pub fn open_goal_seek_dialog(&mut self) {
        let s_idx = self.wb.active_sheet;
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
        self.goal_seek_dialog.target_ref = format!("{}{}", col_index_to_letters(col), pr + 1);
        self.goal_seek_dialog.result_msg.clear();
        self.goal_seek_dialog.open = true;
    }

    /// Akıllı Bölmeleri Dondur: A1'deyken 1. satırı dondurur; başka bir hücredeyken üstündeki satırları ve solundaki sütunları dondurur.
    pub fn toggle_freeze_panes_smart(&mut self) {
        let s_idx = self.wb.active_sheet;
        let frozen = self.wb.sheets[s_idx].freeze_rows > 0 || self.wb.sheets[s_idx].freeze_cols > 0;
        if frozen {
            self.wb.sheets[s_idx].freeze_rows = 0;
            self.wb.sheets[s_idx].freeze_cols = 0;
            self.status_message = "Bölme dondurma kaldırıldı".to_string();
        } else {
            let r = self.selection.anchor.row;
            let c = self.selection.anchor.col;
            if r == 0 && c == 0 {
                self.wb.sheets[s_idx].freeze_rows = 1;
                self.wb.sheets[s_idx].freeze_cols = 0;
                self.status_message = "1. başlık satırı donduruldu".to_string();
            } else {
                self.wb.sheets[s_idx].freeze_rows = r.min(20);
                self.wb.sheets[s_idx].freeze_cols = c.min(10);
                self.status_message = format!(
                    "İlk {} satır ve {} sütun donduruldu",
                    self.wb.sheets[s_idx].freeze_rows,
                    self.wb.sheets[s_idx].freeze_cols
                );
            }
        }
        self.wb.dirty = true;
    }

    /// AnvilGrid "Hücreleri Biçimlendir..." (`Ctrl+1`) penceresini aktif hücre stili ve GERÇEK değeriyle açar.
    pub fn open_format_cells_dialog(&mut self) {
        let cur = self.active_cell_style();
        let s_idx = self.wb.active_sheet;
        let anchor = self.selection.anchor;
        let pr = self.wb.sheets[s_idx].visual_to_physical_row(anchor.row);
        let raw_val = self.wb.sheets[s_idx].get_cell(pr, anchor.col, &self.wb.string_pool);
        let (preview_value, preview_is_fallback) = if raw_val.is_empty() {
            (CellValue::Float(125.50), true)
        } else {
            (raw_val, false)
        };
        self.format_cells_dialog.custom_fmt_text = match &cur.num_fmt {
            anvilgrid_core::NumberFormat::Custom(s) => s.clone(),
            anvilgrid_core::NumberFormat::CurrencyTry => "#,##0.00 \"₺\"".to_string(),
            anvilgrid_core::NumberFormat::CurrencyUsd => "$#,##0.00".to_string(),
            anvilgrid_core::NumberFormat::Percent => "0.00%".to_string(),
            anvilgrid_core::NumberFormat::DateTr => "dd.mm.yyyy".to_string(),
            _ => "#,##0.00".to_string(),
        };
        self.format_cells_dialog.border_color = cur.borders.color;
        self.format_cells_dialog.orig_style = cur.clone();
        self.format_cells_dialog.draft = cur;
        self.format_cells_dialog.preview_value = preview_value;
        self.format_cells_dialog.preview_is_fallback = preview_is_fallback;
        self.format_cells_dialog.font_search.clear();
        self.format_cells_dialog.open = true;
    }

    /// Metni Kaydır açıldığında seçili satırların yüksekliğini çok satırlı metne sığdırır.
    pub fn auto_fit_selected_rows_after_wrap(&mut self) {
        let s_idx = self.wb.active_sheet;
        let vis_rows = self.selected_visual_rows();
        let mut row_changes = Vec::new();
        for vr in vis_rows {
            let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
            let prev_h = self.wb.sheets[s_idx].row_height(pr);
            let pool = &self.wb.string_pool;
            let st = &self.wb.style_table;
            let new_h = self.wb.sheets[s_idx].auto_fit_row(pr, pool, st);
            if (prev_h - new_h).abs() > 0.1 {
                row_changes.push((pr, prev_h, new_h));
            }
        }
        if !row_changes.is_empty() {
            self.wb.dirty = true;
        }
    }

    /// Belirtilen fiziksel satıra `count` boş satır ekler, TÜM sayfalardaki ve tanımlı adlardaki
    /// formül başvurularını otomatik aşağı kaydırır, izleme penceresini günceller ve yeniden hesaplar.
    pub fn insert_rows_at(&mut self, at_phys_row: usize, count: usize) {
        if count == 0 {
            return;
        }
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            self.status_message =
                "Sayfa korumalı! Satır eklemek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        let cur_rows = self.wb.sheets[s_idx].row_count;
        if at_phys_row >= cur_rows {
            self.status_message = "Boş sanal alanda satır eklenmesine gerek yok".to_string();
            return;
        }
        let count = count.min(crate::grid::EXCEL_MAX_ROWS.saturating_sub(cur_rows));
        if count == 0 {
            self.status_message =
                "Maksimum Excel satır sınırına (1.048.576) ulaşıldı; yeni satır eklenemedi."
                    .to_string();
            return;
        }
        let prev_formulas: Vec<((u32, u32), String)> = if !self.wb.sheets[s_idx].formulas.is_empty() {
            self.wb.sheets[s_idx]
                .formulas
                .iter()
                .map(|(&k, v)| (k, v.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let prev_all_formulas = self.wb.snapshot_all_formulas();
        let prev_defined_names = self.wb.defined_names.clone();
        let prev_all_cond_formats = self.wb.snapshot_all_cond_formats();
        crate::diagnostics::set_last_cmd(crate::diagnostics::CmdTag::InsertRows);
        let prev_row_meta = self.wb.sheets[s_idx].snapshot_row_metadata();
        self.wb.sheets[s_idx].insert_empty_rows_bulk(at_phys_row, count);
        anvilgrid_formula::rewrite_workbook_formulas_on_rows_inserted(
            &mut self.wb,
            s_idx,
            at_phys_row,
            count,
        );
        self.shift_watch_cells_on_rows_inserted(s_idx, at_phys_row, count);
        let after_formulas: Vec<((u32, u32), String)> = if !self.wb.sheets[s_idx].formulas.is_empty()
            || !prev_formulas.is_empty()
        {
            self.wb.sheets[s_idx]
                .formulas
                .iter()
                .map(|(&k, v)| (k, v.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let after_all_formulas = self.wb.snapshot_all_formulas();
        let after_defined_names = self.wb.defined_names.clone();
        let after_all_cond_formats = self.wb.snapshot_all_cond_formats();
        self.chart_series_cache.retain(|&(si, _), _| si != s_idx);
        self.wb.undo_stack.push(anvilgrid_core::UndoAction::InsertRow {
            sheet_idx: s_idx,
            at_row: at_phys_row,
            count,
            prev_formulas,
            after_formulas,
            prev_all_formulas,
            after_all_formulas,
            prev_defined_names,
            after_defined_names,
            prev_row_meta,
            prev_all_cond_formats,
            after_all_cond_formats,
        });
        self.wb.dirty = true;
        if self.wb.sheets[s_idx].filter.has_active_rules() {
            self.wb.recompute_filter(s_idx);
        }
        self.recalc_if_needed();
        self.sync_formula_bar_from_selection();
        self.status_message = if count == 1 {
            "Yeni boş satır eklendi".to_string()
        } else {
            format!("{} yeni boş satır eklendi", count)
        };
    }

    /// G09 & G11: Belirtilen sütun konumuna `count` boş sütun ekler, tüm sayfalardaki formülleri kaydırır
    /// ve `Ctrl+Z` ile tamamen geri alınabilir `UndoAction::InsertCol` kaydeder.
    pub fn insert_cols_at(&mut self, at_col: usize, count: usize) {
        if count == 0 {
            return;
        }
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            self.status_message =
                "Sayfa korumalı! Sütun eklemek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        let cur_cols = self.wb.sheets[s_idx].col_count();
        if at_col >= cur_cols {
            self.status_message = "Boş sanal alanda sütun eklenmesine gerek yok".to_string();
            return;
        }
        let count = count.min(crate::grid::EXCEL_MAX_COLS.saturating_sub(cur_cols));
        if count == 0 {
            self.status_message =
                "Maksimum Excel sütun sınırına (16.384 / XFD) ulaşıldı; yeni sütun eklenemedi."
                    .to_string();
            return;
        }
        let prev_all_formulas = self.wb.snapshot_all_formulas();
        let prev_defined_names = self.wb.defined_names.clone();
        let prev_all_cond_formats = self.wb.snapshot_all_cond_formats();
        for _ in 0..count {
            self.wb.sheets[s_idx].insert_empty_col(at_col);
        }
        anvilgrid_formula::rewrite_workbook_formulas_on_cols_inserted(
            &mut self.wb,
            s_idx,
            at_col,
            count,
        );
        self.shift_watch_cells_on_cols_inserted(s_idx, at_col, count);
        if let Some(ref mut ap) = self.active_pivot {
            if ap.spec.source_sheet == s_idx {
                if ap.spec.row_col >= at_col {
                    ap.spec.row_col += count;
                }
                if ap.spec.val_col >= at_col {
                    ap.spec.val_col += count;
                }
                if let Some(ref mut cc) = ap.spec.col_col {
                    if *cc >= at_col {
                        *cc += count;
                    }
                }
                if let Some(ref mut fc) = ap.filter_col {
                    if *fc >= at_col {
                        *fc += count;
                    }
                }
            }
        }
        self.chart_series_cache.retain(|&(si, _), _| si != s_idx);
        let after_all_formulas = self.wb.snapshot_all_formulas();
        let after_defined_names = self.wb.defined_names.clone();
        let after_all_cond_formats = self.wb.snapshot_all_cond_formats();
        self.wb
            .undo_stack
            .push(anvilgrid_core::UndoAction::InsertCol {
                sheet_idx: s_idx,
                at_col,
                count,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
            });
        self.wb.dirty = true;
        if self.wb.sheets[s_idx].filter.has_active_rules() {
            self.wb.recompute_filter(s_idx);
        }
        self.recalc_if_needed();
        self.sync_formula_bar_from_selection();
        self.status_message = if count == 1 {
            "Yeni sütun eklendi".to_string()
        } else {
            format!("{} yeni sütun eklendi", count)
        };
    }

    /// G09 & G11: `c0..=c1` sütunlarını siler, sütun verisini/stillerini/meta verilerini ve tüm sayfalardaki
    /// formülleri tam geri alınabilir (`UndoAction::DeleteCol`) olarak kaydedip yeniden hesaplar.
    pub fn delete_cols_range(&mut self, c0: usize, c1: usize) -> usize {
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            self.status_message =
                "Sayfa korumalı! Sütun silmek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return 0;
        }
        let mut removed = 0usize;
        for c in (c0..=c1).rev() {
            if self.wb.sheets[s_idx].columns.len() <= 1 || c >= self.wb.sheets[s_idx].columns.len() {
                continue;
            }
            let col_data = self.wb.sheets[s_idx].columns[c].clone();
            let col_styles = self.wb.sheets[s_idx]
                .styles
                .get(c)
                .cloned()
                .unwrap_or_default();
            let col_width = self.wb.sheets[s_idx].col_width(c);
            let was_hidden = self.wb.sheets[s_idx].hidden_cols.contains(&c);
            let prev_comments: Vec<((u32, u32), String)> = self.wb.sheets[s_idx]
                .comments
                .iter()
                .map(|(&k, v)| (k, v.clone()))
                .collect();
            let prev_hyperlinks: Vec<((u32, u32), String)> = self.wb.sheets[s_idx]
                .hyperlinks
                .iter()
                .map(|(&k, v)| (k, v.clone()))
                .collect();
            let prev_validations = self.wb.sheets[s_idx].validations.clone();
            let prev_cond_formats = self.wb.sheets[s_idx].cond_formats.clone();
            let prev_merged_ranges = self.wb.sheets[s_idx].merged_ranges.clone();
            let prev_filter_rules: Vec<(usize, anvilgrid_core::ColumnFilterRule)> = self.wb.sheets[s_idx]
                .filter
                .rules
                .iter()
                .map(|(&k, v)| (k, v.clone()))
                .collect();
            let prev_all_formulas = self.wb.snapshot_all_formulas();
            let prev_defined_names = self.wb.defined_names.clone();
            let prev_all_cond_formats = self.wb.snapshot_all_cond_formats();
            let prev_charts_len = self.wb.sheets[s_idx].charts.len();

            if self.wb.sheets[s_idx].delete_col(c) {
                anvilgrid_formula::rewrite_workbook_formulas_on_cols_deleted(
                    &mut self.wb,
                    s_idx,
                    c,
                    1,
                );
                self.shift_watch_cells_on_cols_deleted(s_idx, c, 1);
                // Kaynak sayfadan sütun silinince aktif Pivot yapılandırmasını senkronize et (veya geçersizse temizle)
                let mut drop_pivot = false;
                if let Some(ref mut ap) = self.active_pivot {
                    if ap.spec.source_sheet == s_idx {
                        if ap.spec.row_col == c || ap.spec.val_col == c {
                            drop_pivot = true;
                        } else {
                            if ap.spec.row_col > c {
                                ap.spec.row_col -= 1;
                            }
                            if ap.spec.val_col > c {
                                ap.spec.val_col -= 1;
                            }
                            if let Some(cc) = ap.spec.col_col {
                                if cc == c {
                                    ap.spec.col_col = None;
                                } else if cc > c {
                                    ap.spec.col_col = Some(cc - 1);
                                }
                            }
                            if let Some(fc) = ap.filter_col {
                                if fc == c {
                                    ap.filter_col = None;
                                    ap.filter_value = None;
                                } else if fc > c {
                                    ap.filter_col = Some(fc - 1);
                                }
                            }
                        }
                    }
                }
                if drop_pivot {
                    self.active_pivot = None;
                    self.pivot_panel_open = false;
                }
                if self.wb.sheets[s_idx].charts.len() != prev_charts_len {
                    self.floating_chart_layouts
                        .retain(|&(si, ci), _| si != s_idx || ci < self.wb.sheets[s_idx].charts.len());
                }
                self.chart_series_cache.retain(|&(si, _), _| si != s_idx);
                let after_all_formulas = self.wb.snapshot_all_formulas();
                let after_defined_names = self.wb.defined_names.clone();
                let after_all_cond_formats = self.wb.snapshot_all_cond_formats();
                self.wb
                    .undo_stack
                    .push(anvilgrid_core::UndoAction::DeleteCol {
                        sheet_idx: s_idx,
                        at_col: c,
                        col_data,
                        col_styles,
                        col_width,
                        was_hidden,
                        prev_comments,
                        prev_hyperlinks,
                        prev_validations,
                        prev_cond_formats,
                        prev_merged_ranges,
                        prev_filter_rules,
                        prev_all_formulas,
                        after_all_formulas,
                        prev_defined_names,
                        after_defined_names,
                        prev_all_cond_formats,
                        after_all_cond_formats,
                    });
                removed += 1;
            }
        }
        if removed > 0 {
            self.wb.dirty = true;
            if self.wb.sheets[s_idx].filter.has_active_rules() {
                self.wb.recompute_filter(s_idx);
            }
            let max_c = self.wb.sheets[s_idx].col_count().saturating_sub(1);
            self.selection.set_single(self.selection.anchor.row, c0.min(max_c));
            self.recalc_if_needed();
            self.sync_formula_bar_from_selection();
            self.status_message = if removed == 1 {
                "Sütun silindi (Ctrl+Z ile geri alınabilir)".to_string()
            } else {
                format!("{} sütun silindi (Ctrl+Z ile geri alınabilir)", removed)
            };
        }
        removed
    }

    /// Yüzen grafiği siler ve `floating_chart_layouts` indekslerini kaydırarak sonraki grafiklerin
    /// konum/boyut bilgisini korur.
    pub fn remove_floating_chart(&mut self, s_idx: usize, chart_idx: usize) {
        if s_idx >= self.wb.sheets.len() || chart_idx >= self.wb.sheets[s_idx].charts.len() {
            return;
        }
        self.wb.sheets[s_idx].charts.remove(chart_idx);
        let old = std::mem::take(&mut self.floating_chart_layouts);
        for ((si, ci), rect) in old {
            if si == s_idx {
                if ci == chart_idx {
                    continue;
                } else if ci > chart_idx {
                    self.floating_chart_layouts.insert((si, ci - 1), rect);
                } else {
                    self.floating_chart_layouts.insert((si, ci), rect);
                }
            } else {
                self.floating_chart_layouts.insert((si, ci), rect);
            }
        }
        self.selected_floating_obj = None;
        self.wb.dirty = true;
        self.status_message = "Grafik silindi".to_string();
    }

    /// Belirtilen hücre dikdörtgenindeki değer/stil/formül anlık görüntüsünü alır (`ShiftLeft/Up/Right/Down` Undo için).
    fn snapshot_cell_region(
        &self,
        s_idx: usize,
        r0: usize,
        r1: usize,
        c0: usize,
        c1: usize,
    ) -> Vec<(usize, usize, CellValue, anvilgrid_core::StyleId, Option<String>)> {
        let sheet = &self.wb.sheets[s_idx];
        let max_r = r1.min(sheet.row_count.saturating_sub(1));
        let max_c = c1.min(sheet.col_count().saturating_sub(1));
        let mut out = Vec::new();
        if r0 > max_r || c0 > max_c {
            return out;
        }
        for r in r0..=max_r {
            for c in c0..=max_c {
                if out.len() >= 100_000 {
                    return out;
                }
                let val = sheet.get_cell(r, c, &self.wb.string_pool);
                let sid = sheet.get_style_id(r, c);
                let f = sheet.formulas.get(&(r as u32, c as u32)).cloned();
                out.push((r, c, val, sid, f));
            }
        }
        out
    }

    fn push_full_cell_diff_undo(
        &mut self,
        s_idx: usize,
        before: Vec<(usize, usize, CellValue, anvilgrid_core::StyleId, Option<String>)>,
        r0: usize,
        r1: usize,
        c0: usize,
        c1: usize,
    ) {
        let mut before_map = std::collections::HashMap::with_capacity(before.len());
        for (r, c, v, s, f) in before {
            before_map.insert((r, c), (v, s, f));
        }
        let sheet = &self.wb.sheets[s_idx];
        let max_r = r1.min(sheet.row_count.saturating_sub(1));
        let max_c = c1.min(sheet.col_count().saturating_sub(1));
        let mut changes = Vec::new();
        for r in r0..=max_r {
            for c in c0..=max_c {
                let (ov, os, of) = before_map
                    .remove(&(r, c))
                    .unwrap_or((CellValue::Empty, 0, None));
                let nv = sheet.get_cell(r, c, &self.wb.string_pool);
                let ns = sheet.get_style_id(r, c);
                let nf = sheet.formulas.get(&(r as u32, c as u32)).cloned();
                if ov != nv || os != ns || of != nf {
                    changes.push((r, c, ov, nv, os, ns, of, nf));
                }
            }
        }
        if !changes.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes,
                });
        }
    }

    /// MS Excel "Sil" diyaloğundaki seçimi uygular (`Hücreleri sola/yukarı sürükle`, `Tüm satır`, `Tüm sütun`).
    pub fn execute_delete_cells_mode(&mut self, mode: DeleteCellsMode) {
        if self.wb.active_sheet().protected {
            self.status_message =
                "Sayfa korumalı! Silme işlemi için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        let (r0, r1, c0, c1) = self.selection.normalized();
        let s_idx = self.wb.active_sheet;
        match mode {
            DeleteCellsMode::ShiftLeft => {
                let pr0 = self.wb.sheets[s_idx].visual_to_physical_row(r0);
                let pr1 = self.wb.sheets[s_idx].visual_to_physical_row(r1);
                let (a, b) = (pr0.min(pr1), pr0.max(pr1));
                let max_c = self.wb.sheets[s_idx].col_count().saturating_sub(1);
                let before = self.snapshot_cell_region(s_idx, a, b, c0, max_c);
                self.wb.sheets[s_idx].delete_cells_shift_left(
                    a,
                    b,
                    c0,
                    c1,
                    &mut self.wb.string_pool,
                );
                self.push_full_cell_diff_undo(s_idx, before, a, b, c0, max_c);
                self.wb.dirty = true;
                self.status_message = "Hücreler silindi ve sağdakiler sola kaydırıldı (Ctrl+Z ile geri alınabilir)".to_string();
            }
            DeleteCellsMode::ShiftUp => {
                let pr0 = self.wb.sheets[s_idx].visual_to_physical_row(r0);
                let pr1 = self.wb.sheets[s_idx].visual_to_physical_row(r1);
                let (a, b) = (pr0.min(pr1), pr0.max(pr1));
                let max_r = self.wb.sheets[s_idx].row_count.saturating_sub(1);
                let before = self.snapshot_cell_region(s_idx, a, max_r, c0, c1);
                self.wb.sheets[s_idx].delete_cells_shift_up(
                    a,
                    b,
                    c0,
                    c1,
                    &mut self.wb.string_pool,
                );
                self.push_full_cell_diff_undo(s_idx, before, a, max_r, c0, c1);
                self.wb.dirty = true;
                self.status_message = "Hücreler silindi ve alttakiler yukarı kaydırıldı (Ctrl+Z ile geri alınabilir)".to_string();
            }
            DeleteCellsMode::EntireRow => {
                self.delete_selected_rows();
                return;
            }
            DeleteCellsMode::EntireColumn => {
                self.delete_cols_range(c0, c1);
                return;
            }
        }
        if self.wb.sheets.iter().any(|s| !s.formulas.is_empty()) {
            anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        }
        self.sync_formula_bar_from_selection();
    }

    /// MS Excel "Ekle" diyaloğundaki seçimi uygular (`Hücreleri sağa/aşağı sürükle`, `Tüm satır`, `Tüm sütun`).
    pub fn execute_insert_cells_mode(&mut self, mode: InsertCellsMode) {
        if self.wb.active_sheet().protected {
            self.status_message =
                "Sayfa korumalı! Ekleme işlemi için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        let (r0, r1, c0, c1) = self.selection.normalized();
        let s_idx = self.wb.active_sheet;
        match mode {
            InsertCellsMode::ShiftRight => {
                let pr0 = self.wb.sheets[s_idx].visual_to_physical_row(r0);
                let pr1 = self.wb.sheets[s_idx].visual_to_physical_row(r1);
                let (a, b) = (pr0.min(pr1), pr0.max(pr1));
                let old_max_c = self.wb.sheets[s_idx].col_count().saturating_sub(1);
                let before = self.snapshot_cell_region(s_idx, a, b, c0, old_max_c);
                self.wb.sheets[s_idx].insert_cells_shift_right(
                    a,
                    b,
                    c0,
                    c1,
                    &mut self.wb.string_pool,
                );
                let new_max_c = self.wb.sheets[s_idx].col_count().saturating_sub(1);
                self.push_full_cell_diff_undo(s_idx, before, a, b, c0, new_max_c);
                self.wb.dirty = true;
                self.status_message = "Hücre eklendi ve sağa kaydırıldı (Ctrl+Z ile geri alınabilir)".to_string();
            }
            InsertCellsMode::ShiftDown => {
                let pr0 = self.wb.sheets[s_idx].visual_to_physical_row(r0);
                let pr1 = self.wb.sheets[s_idx].visual_to_physical_row(r1);
                let (a, b) = (pr0.min(pr1), pr0.max(pr1));
                let old_max_r = self.wb.sheets[s_idx].row_count.saturating_sub(1);
                let before = self.snapshot_cell_region(s_idx, a, old_max_r, c0, c1);
                self.wb.sheets[s_idx].insert_cells_shift_down(
                    a,
                    b,
                    c0,
                    c1,
                    &mut self.wb.string_pool,
                );
                let new_max_r = self.wb.sheets[s_idx].row_count.saturating_sub(1);
                self.push_full_cell_diff_undo(s_idx, before, a, new_max_r, c0, c1);
                self.wb.dirty = true;
                self.status_message = "Hücre eklendi ve aşağı kaydırıldı (Ctrl+Z ile geri alınabilir)".to_string();
            }
            InsertCellsMode::EntireRow => {
                let count = r1 - r0 + 1;
                let pr = self.wb.sheets[s_idx].visual_to_physical_row(r0);
                self.insert_rows_at(pr, count);
                return;
            }
            InsertCellsMode::EntireColumn => {
                let count = c1 - c0 + 1;
                self.insert_cols_at(c0, count);
                return;
            }
        }
        if self.wb.sheets.iter().any(|s| !s.formulas.is_empty()) {
            anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        }
        self.sync_formula_bar_from_selection();
    }

    pub fn paste_from_clipboard(&mut self) {
        let s_idx = self.wb.active_sheet;
        let start_vr = self.selection.anchor.row;
        let start_c = self.selection.anchor.col;

        // Aktif bir `Ctrl+X` (Kes-Taşı) kaynağını Veri Doğrulama geçene dek `.take()` ETME!
        let pending_cut = self.cut_source_range;
        if let Some((cut_s, cr0, cr1, cc0, cc1)) = pending_cut {
            if cut_s == s_idx {
                let mut violations: Vec<String> = Vec::new();
                for dr in 0..=(cr1.saturating_sub(cr0)) {
                    let spr = self.wb.sheets[s_idx].visual_to_physical_row(cr0 + dr);
                    let dpr = self.wb.sheets[s_idx].visual_to_physical_row(start_vr + dr);
                    for dc in 0..=(cc1.saturating_sub(cc0)) {
                        let sc = cc0 + dc;
                        let col = start_c + dc;
                        if let Some(dv) = self.wb.sheets[s_idx].validation_for_cell(dpr, col) {
                            let check_str = if let Some(f) = self.wb.sheets[s_idx]
                                .formulas
                                .get(&(spr as u32, sc as u32))
                            {
                                f.clone()
                            } else {
                                let cv = self.wb.sheets[s_idx].get_cell(spr, sc, &self.wb.string_pool);
                                cell_value_to_validation_str(&cv)
                            };
                            if let Err(msg) = dv.validate(&check_str) {
                                violations.push(format!(
                                    "{}{} ({})",
                                    col_index_to_letters(col),
                                    dpr + 1,
                                    msg
                                ));
                            }
                        }
                    }
                }
                if !violations.is_empty() {
                    let sample: Vec<&str> = violations.iter().take(3).map(|s| s.as_str()).collect();
                    self.status_message = format!(
                        "Yapıştırma reddedildi — Veri Doğrulama ihlali ({} hücre): {}",
                        violations.len(),
                        sample.join("; ")
                    );
                    self.last_validation_error = true;
                    return;
                }
                self.cut_source_range = None;
                self.move_cell_block((cr0, cr1, cc0, cc1), start_vr, start_c);
                return;
            }
        }
        let cross_sheet_cut = pending_cut.filter(|&(cut_s, ..)| cut_s != s_idx);

        let os_text = if cfg!(test) {
            String::new()
        } else {
            arboard::Clipboard::new()
                .ok()
                .and_then(|mut cb| cb.get_text().ok())
                .unwrap_or_default()
        };

        // [C9] OS panosundaki metin AnvilGrid'den kopyalanan metinle eşleşiyorsa (CRLF/son satır normalize edilerek)
        // VEYA OS panosu boş/erişilemez durumdaysa `internal_clipboard` üzerinden tam sadakatle yapıştır!
        let norm_os = os_text.replace("\r\n", "\n");
        let norm_os_trimmed = norm_os.trim_end_matches('\n');
        let use_internal = self
            .internal_clipboard
            .as_ref()
            .map(|c| {
                let norm_int = c.plain_text.replace("\r\n", "\n");
                cfg!(test)
                    || norm_os_trimmed.is_empty()
                    || norm_int.trim_end_matches('\n') == norm_os_trimmed
            })
            .unwrap_or(false);

        let paste_t0 = Instant::now();
        crate::diagnostics::set_last_cmd(crate::diagnostics::CmdTag::Paste);
        let mut pasted = 0usize;
        let mut any_formula_changed = false;
        let prev_all_formulas_for_cut = if cross_sheet_cut.is_some() {
            self.wb.snapshot_all_formulas()
        } else {
            Vec::new()
        };
        let prev_dn_for_cut = if cross_sheet_cut.is_some() {
            self.wb.defined_names.clone()
        } else {
            std::collections::BTreeMap::new()
        };
        let mut moved_pairs_for_cut: Vec<((usize, usize), (usize, usize))> = Vec::new();
        let mut changes: Vec<(
            usize,
            usize,
            CellValue,
            CellValue,
            anvilgrid_core::StyleId,
            anvilgrid_core::StyleId,
            Option<String>,
            Option<String>,
        )> = Vec::new();

        if use_internal {
            if let Some(clip) = self.internal_clipboard.clone() {
                // G14: Yapıştırmadan önce hedef hücrelerin Veri Doğrulama kurallarını denetle!
                let mut violations: Vec<String> = Vec::new();
                for dr in 0..clip.rows {
                    let vr = start_vr + dr;
                    let phys = self.wb.sheets[s_idx].visual_to_physical_row(vr);
                    for dc in 0..clip.cols {
                        let col = start_c + dc;
                        let (ref cv, ref f_opt, _) = clip.cells[dr * clip.cols + dc];
                        if let Some(dv) = self.wb.sheets[s_idx].validation_for_cell(phys, col) {
                            let check_str = if let Some(f) = f_opt {
                                f.clone()
                            } else {
                                cell_value_to_validation_str(cv)
                            };
                            if let Err(msg) = dv.validate(&check_str) {
                                violations.push(format!(
                                    "{}{} ({})",
                                    col_index_to_letters(col),
                                    phys + 1,
                                    msg
                                ));
                            }
                        }
                    }
                }
                if !violations.is_empty() {
                    let sample: Vec<&str> = violations.iter().take(3).map(|s| s.as_str()).collect();
                    self.status_message = format!(
                        "Yapıştırma reddedildi — Veri Doğrulama ihlali ({} hücre): {}",
                        violations.len(),
                        sample.join("; ")
                    );
                    self.last_validation_error = true;
                    return;
                }
                // Veri Doğrulama geçti: artık kesme kaynağını tüketebiliriz
                if cross_sheet_cut.is_some() {
                    self.cut_source_range = None;
                }
                let cut_sheet_name = cross_sheet_cut
                    .and_then(|(cut_s, ..)| self.wb.sheets.get(cut_s).map(|s| s.name.clone()));

                let mut clipped_ooxml_bounds = false;
                for dr in 0..clip.rows {
                    let vr = start_vr + dr;
                    let phys = self.wb.sheets[s_idx].visual_to_physical_row(vr);
                    if phys >= crate::grid::EXCEL_MAX_ROWS {
                        clipped_ooxml_bounds = true;
                        break;
                    }
                    let src_pr = clip
                        .row_phys_origins
                        .get(dr)
                        .copied()
                        .unwrap_or(clip.origin.0 + dr);
                    for dc in 0..clip.cols {
                        let col = start_c + dc;
                        if col >= crate::grid::EXCEL_MAX_COLS {
                            clipped_ooxml_bounds = true;
                            break;
                        }
                        if self.wb.is_cell_locked(s_idx, phys, col) {
                            continue;
                        }
                        if cross_sheet_cut.is_some() {
                            moved_pairs_for_cut.push(((src_pr, clip.origin.1 + dc), (phys, col)));
                        }
                        let (ref cv, ref f_opt, src_sid) = clip.cells[dr * clip.cols + dc];
                        let old = if self.wb.sheets[s_idx]
                            .spill_sources
                            .contains_key(&(phys as u32, col as u32))
                        {
                            CellValue::Empty
                        } else {
                            self.wb.sheets[s_idx].get_cell(phys, col, &self.wb.string_pool)
                        };
                        let old_sid = self.wb.sheets[s_idx].get_style_id(phys, col);
                        let old_f = self.wb.sheets[s_idx]
                            .formulas
                            .get(&(phys as u32, col as u32))
                            .cloned();
                        let (new_val, new_f) = if let Some(f_str) = f_opt {
                            let target_formula = if let Some(ref src_sname) = cut_sheet_name {
                                // Çapraz sayfa Kes & Yapıştır: göreli kaydırma YAPMA, yerel başvuruları kaynak sayfayla nitele!
                                anvilgrid_formula::qualify_unqualified_refs_for_sheet(
                                    f_str, src_sname,
                                )
                            } else {
                                let row_delta = phys as isize - src_pr as isize;
                                let col_delta = col as isize - (clip.origin.1 + dc) as isize;
                                anvilgrid_formula::shift_formula_references(
                                    f_str, row_delta, col_delta,
                                )
                            };
                            let canonical =
                                anvilgrid_formula::normalize_to_canonical_en(&target_formula);
                            // Sanal hücreye formül yapıştırırken stilin düşmemesi için boyutları önce aç!
                            self.wb.sheets[s_idx].ensure_dimensions(phys + 1, col + 1);
                            self.wb.sheets[s_idx]
                                .formulas
                                .insert((phys as u32, col as u32), canonical.clone());
                            any_formula_changed = true;
                            (cv.clone(), Some(canonical))
                        } else {
                            let removed_f = self.wb.sheets[s_idx]
                                .formulas
                                .remove(&(phys as u32, col as u32));
                            if removed_f.is_some()
                                || self.wb.sheets[s_idx]
                                    .spill_ranges
                                    .contains_key(&(phys as u32, col as u32))
                            {
                                any_formula_changed = true;
                            }
                            self.wb.sheets[s_idx].clear_spill_for_anchor(
                                phys,
                                col,
                                &mut self.wb.string_pool,
                            );
                            self.wb.sheets[s_idx].set_cell_raw(
                                phys,
                                col,
                                cv.clone(),
                                &mut self.wb.string_pool,
                            );
                            (cv.clone(), None)
                        };
                        // Korumalı sayfada kilitsiz bir giriş hücresine kilitli kaynak yapıştırılırken hedef kilitsizliğini koru!
                        let applied_sid = if self.wb.sheets[s_idx].protected {
                            let target_locked = self.wb.style_table.get(old_sid).locked;
                            let src_st = self.wb.style_table.get(src_sid);
                            if src_st.locked != target_locked {
                                let mut adj = src_st.clone();
                                adj.locked = target_locked;
                                self.wb.style_table.intern(adj)
                            } else {
                                src_sid
                            }
                        } else {
                            src_sid
                        };
                        self.wb.sheets[s_idx].set_style_id(phys, col, applied_sid);
                        if (old != new_val || old_sid != applied_sid || old_f != new_f)
                            && changes.len() < 1_000_000
                        {
                            changes.push((phys, col, old, new_val, old_sid, applied_sid, old_f, new_f));
                        }
                        pasted += 1;
                    }
                }
                if clipped_ooxml_bounds {
                    self.status_message =
                        "Yapıştırma Excel sınırına (XFD1048576) göre kırpıldı.".to_string();
                }
                if !clip.merged_ranges.is_empty() {
                    self.apply_pasted_merges(s_idx, start_vr, start_c, &clip.merged_ranges, false);
                }
            }
        } else {
            // Harici uygulama (Excel / Word / tarayıcı) panosunda zengin `CF_HTML` tablosu varsa kenarlık, dolgu ve stillerle yapıştır!
            if let Some(raw_html) = crate::rich_clipboard::read_cf_html_from_os_clipboard() {
                if let Some(table) = crate::rich_clipboard::parse_cf_html_table(&raw_html) {
                    if cross_sheet_cut.is_some() {
                        self.cut_source_range = None;
                    }
                    if self.paste_external_html_table(&table, PasteSpecialMode::All, false) {
                        return;
                    }
                }
            }
            let text = os_text;
            if text.is_empty() {
                // Metin yoksa Windows/OS panosundaki bitmap görselini (CF_DIB / CF_DIBV5) PNG olarak göm!
                if !cfg!(test) {
                    if let Some(img_data) = arboard::Clipboard::new()
                        .ok()
                        .and_then(|mut cb| cb.get_image().ok())
                    {
                        if let Err(e) = self.paste_rgba_image(
                            img_data.width as u32,
                            img_data.height as u32,
                            img_data.bytes.into_owned(),
                        ) {
                            self.status_message = e;
                        }
                    }
                }
                return;
            }
            let parsed_rows = parse_tsv_cells(&text);
            // G14: Metin/OS panosundan yapıştırmadan önce Veri Doğrulama kontrolü
            let mut violations: Vec<String> = Vec::new();
            for (dr, row_fields) in parsed_rows.iter().enumerate() {
                let vr = start_vr + dr;
                let phys = self.wb.sheets[s_idx].visual_to_physical_row(vr);
                for (dc, field) in row_fields.iter().enumerate() {
                    let col = start_c + dc;
                    if let Some(dv) = self.wb.sheets[s_idx].validation_for_cell(phys, col) {
                        if let Err(msg) = dv.validate(field) {
                            violations.push(format!(
                                "{}{} ({})",
                                col_index_to_letters(col),
                                phys + 1,
                                msg
                            ));
                        }
                    }
                }
            }
            if !violations.is_empty() {
                let sample: Vec<&str> = violations.iter().take(3).map(|s| s.as_str()).collect();
                self.status_message = format!(
                    "Yapıştırma reddedildi — Veri Doğrulama ihlali ({} hücre): {}",
                    violations.len(),
                    sample.join("; ")
                );
                self.last_validation_error = true;
                return;
            }
            if cross_sheet_cut.is_some() {
                self.cut_source_range = None;
            }
            for (dr, row_fields) in parsed_rows.iter().enumerate() {
                let vr = start_vr + dr;
                let phys = self.wb.sheets[s_idx].visual_to_physical_row(vr);
                if phys >= crate::grid::EXCEL_MAX_ROWS {
                    break;
                }
                for (dc, field) in row_fields.iter().enumerate() {
                    let col = start_c + dc;
                    if col >= crate::grid::EXCEL_MAX_COLS {
                        break;
                    }
                    if self.wb.is_cell_locked(s_idx, phys, col) {
                        continue;
                    }
                    let old = if self.wb.sheets[s_idx]
                        .spill_sources
                        .contains_key(&(phys as u32, col as u32))
                    {
                        CellValue::Empty
                    } else {
                        self.wb.sheets[s_idx].get_cell(phys, col, &self.wb.string_pool)
                    };
                    let sid = self.wb.sheets[s_idx].get_style_id(phys, col);
                    let old_f = self.wb.sheets[s_idx]
                        .formulas
                        .get(&(phys as u32, col as u32))
                        .cloned();
                    let (new_val, new_f) = if field.trim_start().starts_with('=') {
                        let canonical = anvilgrid_formula::normalize_to_canonical_en(field);
                        self.wb.sheets[s_idx].ensure_dimensions(phys + 1, col + 1);
                        self.wb.sheets[s_idx]
                            .formulas
                            .insert((phys as u32, col as u32), canonical.clone());
                        any_formula_changed = true;
                        (CellValue::Empty, Some(canonical))
                    } else {
                        let removed_f = self.wb.sheets[s_idx]
                            .formulas
                            .remove(&(phys as u32, col as u32));
                        if removed_f.is_some()
                            || self.wb.sheets[s_idx]
                                .spill_ranges
                                .contains_key(&(phys as u32, col as u32))
                        {
                            any_formula_changed = true;
                        }
                        self.wb.sheets[s_idx].clear_spill_for_anchor(
                            phys,
                            col,
                            &mut self.wb.string_pool,
                        );
                        let val = CellValue::parse_user_input(field);
                        self.wb.sheets[s_idx].set_cell_raw(
                            phys,
                            col,
                            val.clone(),
                            &mut self.wb.string_pool,
                        );
                        (val, None)
                    };
                    if (old != new_val || old_f != new_f) && changes.len() < 1_000_000 {
                        changes.push((phys, col, old, new_val, sid, sid, old_f, new_f));
                    }
                    pasted += 1;
                }
            }
        }
        // Sayfalar arası Ctrl+X kaynak hücrelerini (değer + stil + taşma) temizle ve bağımlı formülleri hedefe yönlendir (G10)!
        if let Some((cut_s, cr0, cr1, cc0, cc1)) = cross_sheet_cut {
            if cut_s < self.wb.sheets.len() && pasted > 0 {
                if moved_pairs_for_cut.is_empty() {
                    for (dr, vr) in (cr0..=cr1).enumerate() {
                        let sr = self.wb.sheets[cut_s].visual_to_physical_row(vr);
                        let dr_phys = self.wb.sheets[s_idx].visual_to_physical_row(start_vr + dr);
                        for (dc, c) in (cc0..=cc1).enumerate() {
                            moved_pairs_for_cut.push(((sr, c), (dr_phys, start_c + dc)));
                        }
                    }
                }
                let mut combined_cell_changes: Vec<(
                    usize,
                    usize,
                    usize,
                    CellValue,
                    CellValue,
                    anvilgrid_core::StyleId,
                    anvilgrid_core::StyleId,
                )> = Vec::new();
                for (r, c, old_v, new_v, old_s, new_s, _, _) in &changes {
                    combined_cell_changes.push((
                        s_idx,
                        *r,
                        *c,
                        old_v.clone(),
                        new_v.clone(),
                        *old_s,
                        *new_s,
                    ));
                }
                for &((r, c), _) in &moved_pairs_for_cut {
                    if self.wb.is_cell_locked(cut_s, r, c) {
                        continue;
                    }
                    self.wb.sheets[cut_s].clear_spill_for_anchor(r, c, &mut self.wb.string_pool);
                    let old = self.wb.sheets[cut_s].get_cell(r, c, &self.wb.string_pool);
                    let old_sid = self.wb.sheets[cut_s].get_style_id(r, c);
                    let old_f = self.wb.sheets[cut_s].formulas.remove(&(r as u32, c as u32));
                    if !old.is_empty() || old_f.is_some() || old_sid != 0 {
                        self.wb.sheets[cut_s].set_cell_raw(
                            r,
                            c,
                            CellValue::Empty,
                            &mut self.wb.string_pool,
                        );
                        self.wb.sheets[cut_s].set_style_id(r, c, 0);
                        combined_cell_changes.push((
                            cut_s,
                            r,
                            c,
                            old,
                            CellValue::Empty,
                            old_sid,
                            0,
                        ));
                    }
                }
                anvilgrid_formula::redirect_formulas_on_cell_map(
                    &mut self.wb,
                    cut_s,
                    s_idx,
                    &moved_pairs_for_cut,
                );
                let after_all_formulas = self.wb.snapshot_all_formulas();
                let after_defined_names = self.wb.defined_names.clone();
                self.wb
                    .undo_stack
                    .push(anvilgrid_core::UndoAction::MoveCellsWithFormulas {
                        sheet_idx: s_idx,
                        cell_changes: combined_cell_changes,
                        prev_all_formulas: prev_all_formulas_for_cut,
                        after_all_formulas,
                        prev_defined_names: prev_dn_for_cut,
                        after_defined_names,
                    });
                self.wb.dirty = true;
                self.wb.bump_formula_version();
                if self.wb.sheets[cut_s].filter.has_active_rules() {
                    self.wb.recompute_filter(cut_s);
                }
            }
            self.recalc_if_needed();
        } else if !changes.is_empty() {
            if any_formula_changed {
                self.wb.bump_formula_version();
            }
            self.recalc_if_needed();
            if any_formula_changed {
                for ch in &mut changes {
                    if ch.7.is_some() {
                        ch.3 = self.wb.sheets[s_idx].get_cell(ch.0, ch.1, &self.wb.string_pool);
                    }
                }
            }
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes,
                });
            self.wb.undo_stack.set_last_label("Yapıştır");
            self.wb.dirty = true;
        }
        self.wb.sheets[s_idx].finalize_dimensions();
        if self.wb.sheets[s_idx].filter.has_active_rules() {
            self.wb.recompute_filter(s_idx);
        }
        if use_internal && cross_sheet_cut.is_none() && pasted > 0 {
            if let Some(ref clip) = self.internal_clipboard {
                self.last_paste_ctx = Some(LastPasteContext {
                    sheet_idx: s_idx,
                    start_vr,
                    start_c,
                    rows: clip.rows,
                    cols: clip.cols,
                    mode: PasteSpecialMode::All,
                    transpose: false,
                    post_paste_rev: self.wb.undo_stack.current_rev(),
                    prev_row_heights: Vec::new(),
                    prev_col_widths: Vec::new(),
                });
                self.smart_paste_menu_open = false;
            }
        }
        crate::diagnostics::record_op_timing(
            "paste",
            paste_t0.elapsed().as_millis(),
            &format!("cells={pasted}"),
        );
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.status_message = format!("{} hücre yapıştırıldı", pasted);
    }

    pub fn clear_selected_cells(&mut self) {
        let (r0, r1, c0, c1) = self.selection.normalized();
        let s_idx = self.wb.active_sheet;
        let anchor_pr = self.wb.sheets[s_idx]
            .visual_to_physical_row(r0);
        if self.wb.is_cell_locked(s_idx, anchor_pr, c0) {
            self.status_message =
                "Bu hücre korumalı! Temizlemek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        let vis_total = self.wb.sheets[s_idx]
            .filter
            .visible_row_count(self.wb.sheets[s_idx].row_count);
        let end_r = r1.min(vis_total.saturating_sub(1));
        let end_c = c1.min(self.wb.sheets[s_idx].col_count().saturating_sub(1));

        // Formül Koruması aktifse ve seçimde en az bir formül hücresi varsa silmeden önce onay iste!
        if self.formula_overwrite_guard {
            let mut f_cells = Vec::new();
            for vr in r0..=end_r {
                let Some(pr) = self.wb.sheets[s_idx].filter.physical_row(vr) else {
                    continue;
                };
                for c in c0..=end_c {
                    if let Some(f) = self.wb.sheets[s_idx].formulas.get(&(pr as u32, c as u32)) {
                        f_cells.push((
                            pr,
                            c,
                            anvilgrid_formula::format_formula_for_display(f, self.turkish_formulas),
                        ));
                    }
                }
            }
            if !f_cells.is_empty() {
                self.pending_formula_overwrite = Some(PendingFormulaOverwrite::ClearSelection {
                    sheet_idx: s_idx,
                    formula_cells: f_cells,
                });
                self.status_message =
                    "Formül Koruması: Formül hücrelerini silmek için onay bekleniyor".to_string();
                return;
            }
        }
        self.clear_selected_cells_unchecked();
    }

    fn clear_selected_cells_unchecked(&mut self) {
        let (r0, r1, c0, c1) = self.selection.normalized();
        let s_idx = self.wb.active_sheet;
        let vis_total = self.wb.sheets[s_idx]
            .filter
            .visible_row_count(self.wb.sheets[s_idx].row_count);
        let end_r = r1.min(vis_total.saturating_sub(1));
        let end_c = c1.min(self.wb.sheets[s_idx].col_count().saturating_sub(1));
        let mut changes: Vec<(
            usize,
            usize,
            CellValue,
            CellValue,
            anvilgrid_core::StyleId,
            anvilgrid_core::StyleId,
            Option<String>,
            Option<String>,
        )> = Vec::new();

        for vr in r0..=end_r {
            let Some(pr) = self.wb.sheets[s_idx].filter.physical_row(vr) else {
                continue;
            };
            for c in c0..=end_c {
                if self.wb.is_cell_locked(s_idx, pr, c) {
                    continue;
                }
                let old = self.wb.sheets[s_idx].get_cell(pr, c, &self.wb.string_pool);
                let old_f = self.wb.sheets[s_idx].formulas.remove(&(pr as u32, c as u32));
                if self.wb.sheets[s_idx].spill_ranges.contains_key(&(pr as u32, c as u32)) {
                    self.wb.sheets[s_idx].clear_spill_for_anchor(pr, c, &mut self.wb.string_pool);
                }
                if !old.is_empty() || old_f.is_some() {
                    let sid = self.wb.sheets[s_idx].get_style_id(pr, c);
                    self.wb.sheets[s_idx].set_cell_raw(
                        pr,
                        c,
                        CellValue::Empty,
                        &mut self.wb.string_pool,
                    );
                    changes.push((pr, c, old, CellValue::Empty, sid, sid, old_f, None));
                }
            }
        }
        if !changes.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes,
                });
            self.wb.undo_stack.set_last_label("İçeriği Temizle");
            self.wb.dirty = true;
            self.wb.bump_formula_version();
            self.recalc_if_needed();
            self.last_paste_ctx = None;
            self.smart_paste_menu_open = false;
            self.sync_formula_bar_from_selection();
            self.stats_dirty = true;
        }
    }

    /// Formül Koruması onay penceresinde "Yine de Değiştir" seçildiğinde bekleyen değişikliği uygular.
    pub fn confirm_formula_overwrite(&mut self) {
        let Some(pending) = self.pending_formula_overwrite.take() else {
            return;
        };
        let prev_guard = self.formula_overwrite_guard;
        self.formula_overwrite_guard = false;
        match pending {
            PendingFormulaOverwrite::EditCell {
                sheet_idx,
                phys_row,
                col,
                new_text,
                ..
            } => {
                if sheet_idx < self.wb.sheets.len() {
                    self.wb.active_sheet = sheet_idx;
                    let vis_r = self.physical_to_visual_row(sheet_idx, phys_row);
                    self.selection.set_single(vis_r, col);
                    self.edit_buffer = new_text;
                    self.editing = true;
                    self.commit_edit();
                }
            }
            PendingFormulaOverwrite::ClearSelection { sheet_idx, .. } => {
                if sheet_idx < self.wb.sheets.len() {
                    self.wb.active_sheet = sheet_idx;
                    self.clear_selected_cells_unchecked();
                }
            }
        }
        self.formula_overwrite_guard = prev_guard;
    }

    /// Seçili görünür satır sayısını ayırma yapmadan `O(extra_rows)` sürede döndürür (durum çubuğu için 0 tahsis).
    pub fn selected_visual_row_count(&self) -> usize {
        let (r0, r1, _, _) = self.selection.normalized();
        let sheet = self.wb.active_sheet();
        let max_vis = sheet.filter.visible_row_count(sheet.row_count);
        if max_vis == 0 {
            return 0;
        }
        let end_r = r1.min(max_vis - 1);
        let mut count = if r0 <= end_r { end_r - r0 + 1 } else { 0 };
        for &er in &self.selected_extra_rows {
            if er < max_vis && !(r0 <= end_r && er >= r0 && er <= end_r) {
                count += 1;
            }
        }
        count
    }

    /// Seçili tüm görsel satırları (aralık + `Ctrl+Tık` ek satırlar) sıralı ve benzersiz döndürür.
    pub fn selected_visual_rows(&self) -> Vec<usize> {
        let (r0, r1, _, _) = self.selection.normalized();
        let sheet = self.wb.active_sheet();
        let max_vis = sheet.filter.visible_row_count(sheet.row_count);
        if max_vis == 0 {
            return Vec::new();
        }
        let end_r = r1.min(max_vis - 1);
        let mut set: AHashSet<usize> = AHashSet::new();
        if r0 <= end_r {
            for r in r0..=end_r {
                set.insert(r);
            }
        }
        for &er in &self.selected_extra_rows {
            if er < max_vis {
                set.insert(er);
            }
        }
        let mut out: Vec<usize> = set.into_iter().collect();
        out.sort_unstable();
        out
    }

    pub fn is_visual_row_selected(&self, vr: usize) -> bool {
        let (r0, r1, _, _) = self.selection.normalized();
        (vr >= r0 && vr <= r1) || self.selected_extra_rows.contains(&vr)
    }

    /// Fareyle seçilen görünür satırları siler — filtreli satırlar arasındaki GİZLİ satırlara dokunmaz!
    pub fn delete_selected_rows(&mut self) {
        if self.wb.active_sheet().protected {
            self.status_message =
                "Sayfa korumalı! Satır silmek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        let vis_rows = self.selected_visual_rows();
        if vis_rows.is_empty() {
            return;
        }
        let s_idx = self.wb.active_sheet;
        let filter_on = self.wb.sheets[s_idx].filter.enabled;
        let header_row = self.wb.sheets[s_idx].filter.header_row;

        let mut phys_rows = Vec::with_capacity(vis_rows.len());
        for vr in &vis_rows {
            if let Some(pr) = self.wb.sheets[s_idx].filter.physical_row(*vr) {
                // Filtre açıkken birden fazla satır seçildiyse başlık satırını yanlışlıkla silmeyi önle
                if filter_on && pr == header_row && vis_rows.len() > 1 {
                    continue;
                }
                phys_rows.push(pr as u32);
            }
        }
        if phys_rows.is_empty() {
            return;
        }
        let first_vis = vis_rows[0];
        let t0 = Instant::now();
        let mut phys_sorted = phys_rows.clone();
        phys_sorted.sort_unstable();
        phys_sorted.dedup();
        let prev_all_cf = self.wb.snapshot_all_cond_formats();
        let deleted = self.wb.delete_rows_by_indices(s_idx, &phys_sorted, true);
        if deleted > 0 {
            anvilgrid_formula::rewrite_workbook_formulas_on_rows_deleted(
                &mut self.wb,
                s_idx,
                &phys_sorted,
            );
            self.shift_watch_cells_on_rows_deleted(s_idx, &phys_sorted);
            if !self.wb.sheets[s_idx].formulas.is_empty() {
                let after_f: Vec<((u32, u32), String)> = self.wb.sheets[s_idx]
                    .formulas
                    .iter()
                    .map(|(&k, v)| (k, v.clone()))
                    .collect();
                self.wb.undo_stack.set_last_after_formulas(after_f);
            }
            let after_all = self.wb.snapshot_all_formulas();
            let after_dn = self.wb.defined_names.clone();
            self.wb
                .undo_stack
                .set_last_after_all_formulas(after_all, after_dn);
            let after_all_cf = self.wb.snapshot_all_cond_formats();
            self.wb
                .undo_stack
                .patch_last_row_delete_cond_formats(prev_all_cf, after_all_cf);
            self.chart_series_cache.retain(|&(si, _), _| si != s_idx);
            anvilgrid_formula::FormulaEngine::invalidate_cache();
            if self.wb.sheets.iter().any(|s| !s.formulas.is_empty()) {
                anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
            }
            self.selected_extra_rows.clear();
            let new_vis_count = self.wb.sheets[s_idx]
                .filter
                .visible_row_count(self.wb.sheets[s_idx].row_count);
            let target_vr = first_vis.min(new_vis_count.saturating_sub(1));
            self.selection.set_single(target_vr, self.selection.anchor.col);
            self.is_full_row_selection = false;
            self.sync_formula_bar_from_selection();
            self.refresh_ram_usage();
            self.status_message = format!(
                "Seçili {} satır silindi ({} ms) — Gizli satırlar korundu, RAM: {:.0} MB (Ctrl+Z ile geri alınabilir)",
                deleted,
                t0.elapsed().as_millis(),
                self.last_ram_mb
            );
        }
    }

    pub fn execute_delete_filtered_visible_rows(&mut self) {
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            self.status_message =
                "Sayfa korumalı! Satır silmek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        let t0 = Instant::now();
        let header = self.wb.sheets[s_idx].filter.header_row;
        let mut deleted_rows: Vec<u32> = if self.wb.sheets[s_idx].filter.has_active_rules() {
            self.wb.sheets[s_idx]
                .filter
                .visible_rows
                .iter()
                .copied()
                .filter(|&r| (r as usize) > header)
                .collect()
        } else {
            Vec::new()
        };
        deleted_rows.sort_unstable();
        let deleted = self.wb.delete_filtered_visible_rows(s_idx);
        if deleted > 0 && !deleted_rows.is_empty() {
            anvilgrid_formula::rewrite_sheet_formulas_on_rows_deleted(
                &mut self.wb,
                s_idx,
                &deleted_rows,
            );
            let after_f: Vec<((u32, u32), String)> = self.wb.sheets[s_idx]
                .formulas
                .iter()
                .map(|(&k, v)| (k, v.clone()))
                .collect();
            self.wb.undo_stack.set_last_after_formulas(after_f);
            let after_all = self.wb.snapshot_all_formulas();
            let after_dn = self.wb.defined_names.clone();
            self.wb
                .undo_stack
                .set_last_after_all_formulas(after_all, after_dn);
            self.shift_watch_cells_on_rows_deleted(s_idx, &deleted_rows);
            self.recalc_if_needed();
        }
        self.scroll_y = 0.0;
        self.selection.set_single(0, 0);
        self.sync_formula_bar_from_selection();
        self.refresh_ram_usage();
        self.status_message = format!(
            "Filtrelenen {} satır anında silindi ({} ms) — RAM: {:.0} MB (Ctrl+Z ile geri alınabilir)",
            deleted,
            t0.elapsed().as_millis(),
            self.last_ram_mb
        );
    }

    pub fn execute_keep_only_filtered_rows(&mut self) {
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            self.status_message =
                "Sayfa korumalı! Satır silmek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        let t0 = Instant::now();
        let header = self.wb.sheets[s_idx].filter.header_row;
        let mut deleted_rows: Vec<u32> = if self.wb.sheets[s_idx].filter.has_active_rules() {
            ((header + 1)..self.wb.sheets[s_idx].row_count)
                .filter(|&r| !self.wb.sheets[s_idx].filter.visible_mask.get(r))
                .map(|r| r as u32)
                .collect()
        } else {
            Vec::new()
        };
        deleted_rows.sort_unstable();
        let deleted = self.wb.delete_filtered_hidden_rows(s_idx);
        if deleted > 0 && !deleted_rows.is_empty() {
            anvilgrid_formula::rewrite_workbook_formulas_on_rows_deleted(
                &mut self.wb,
                s_idx,
                &deleted_rows,
            );
            let after_f: Vec<((u32, u32), String)> = self.wb.sheets[s_idx]
                .formulas
                .iter()
                .map(|(&k, v)| (k, v.clone()))
                .collect();
            self.wb.undo_stack.set_last_after_formulas(after_f);
            let after_all = self.wb.snapshot_all_formulas();
            let after_dn = self.wb.defined_names.clone();
            self.wb
                .undo_stack
                .set_last_after_all_formulas(after_all, after_dn);
            self.shift_watch_cells_on_rows_deleted(s_idx, &deleted_rows);
            self.recalc_if_needed();
        }
        self.scroll_y = 0.0;
        self.selection.set_single(0, 0);
        self.sync_formula_bar_from_selection();
        self.refresh_ram_usage();
        self.status_message = format!(
            "Gizli {} satır silindi, yalnızca filtrelenenler tutuldu ({} ms) — RAM: {:.0} MB",
            deleted,
            t0.elapsed().as_millis(),
            self.last_ram_mb
        );
    }

    pub fn execute_delete_empty_rows(&mut self) -> usize {
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            self.status_message =
                "Sayfa korumalı! Satır silmek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return 0;
        }
        let t0 = Instant::now();
        let deleted_rows = self.wb.delete_empty_rows_detailed(s_idx);
        let n = deleted_rows.len();
        if !deleted_rows.is_empty() {
            anvilgrid_formula::rewrite_workbook_formulas_on_rows_deleted(
                &mut self.wb,
                s_idx,
                &deleted_rows,
            );
            let after_f: Vec<((u32, u32), String)> = self.wb.sheets[s_idx]
                .formulas
                .iter()
                .map(|(&k, v)| (k, v.clone()))
                .collect();
            self.wb.undo_stack.set_last_after_formulas(after_f);
            let after_all = self.wb.snapshot_all_formulas();
            let after_dn = self.wb.defined_names.clone();
            self.wb
                .undo_stack
                .set_last_after_all_formulas(after_all, after_dn);
            self.shift_watch_cells_on_rows_deleted(s_idx, &deleted_rows);
            self.recalc_if_needed();
        }
        self.sync_formula_bar_from_selection();
        self.refresh_ram_usage();
        self.status_message = format!(
            "{} boş satır silindi ({} ms) — RAM: {:.0} MB",
            n,
            t0.elapsed().as_millis(),
            self.last_ram_mb
        );
        n
    }

    pub fn poll_background_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.bg_rx.try_recv() {
            self.busy_label = None;
            match ev {
                BgTaskResult::OpenedWorkbook { result, elapsed_ms } => match result {
                    Ok(mut wb) => {
                        anvilgrid_formula::FormulaEngine::invalidate_cache();
                        if wb.sheets.iter().any(|s| !s.formulas.is_empty()) {
                            anvilgrid_formula::FormulaEngine::recalculate_all(&mut wb);
                        }
                        wb.mark_clean();
                        let rows = wb.active_sheet().row_count;
                        let cols = wb.active_sheet().col_count();
                        let sheets = wb.sheets.len();
                        self.wb = wb;
                        self.wb.undo_stack.clear();
                        self.wb.mark_clean();
                        self.last_autorecovered_rev = self.workbook_change_rev();
                        self.last_autorecover_save = Instant::now();
                        crate::diagnostics::record_op_timing(
                            "open",
                            elapsed_ms,
                            &format!("sheets={sheets} rows={rows} cols={cols}"),
                        );
                        self.cut_source_range = None;
                        self.internal_clipboard = None;
                        self.floating_chart_layouts.clear();
                        self.image_tex_cache.clear();
                        self.image_tex_failed.clear();
                        self.cached_cf = None;
                        self.slicer_unique_cache.clear();
                        self.chart_series_cache.clear();
                        self.pivot_filter_vals_cache = None;
                        self.cached_row_metrics = None;
                        self.fonts.clear_cell_used_keys();
                        self.find_dialog.matches.clear();
                        self.find_dialog.detailed_matches.clear();
                        self.find_dialog.total_match_count = 0;
                        self.find_dialog.current_match = 0;
                        self.find_dialog.status.clear();
                        self.compare_sheets_dialog = Default::default();
                        self.vat_tevkifat_dialog = Default::default();
                        self.text_numbers_dialog = Default::default();
                        self.side_by_side_enabled = false;
                        self.side_by_side_active_pane = false;
                        self.side_by_side_editing_right = false;
                        self.last_paste_ctx = None;
                        self.smart_paste_menu_open = false;
                        // G12: Yeni dosya açıldığında İzleme Penceresini ve denetim oklarını temizle
                        self.watch_cells.clear();
                        self.needs_recalc = false;
                        self.audit_arrows.clear();
                        self.cross_sheet_precedents.clear();
                        // G15: Senaryo taslaklarını sıfırla
                        self.scenario_dialog = Default::default();
                        self.active_pivot = None;
                        self.pivot_panel_open = false;
                        self.scroll_x = 0.0;
                        self.scroll_y = 0.0;
                        self.selection = Selection::default();
                        self.reset_transient_interaction_state();
                        self.sync_formula_bar_from_selection();
                        self.refresh_ram_usage();
                        self.status_message = format!(
                            "Açıldı: {} sayfa, {} satır × {} sütun ({} ms) — RAM: {:.0} MB",
                            sheets, rows, cols, elapsed_ms, self.last_ram_mb
                        );
                    }
                    Err(e) => {
                        self.status_message = format!("Dosya açılamadı: {}", e);
                    }
                },
                BgTaskResult::RecalcComplete {
                    wb,
                    report,
                    cancelled,
                    elapsed_ms,
                } => {
                    self.bg_progress = None;
                    if cancelled || wb.is_none() {
                        self.status_message =
                            "Hesaplama güvenli biçimde iptal edildi — verileriniz korundu"
                                .to_string();
                    } else if let Some(mut new_wb) = wb {
                        let prev_undo = std::mem::take(&mut self.wb.undo_stack);
                        new_wb.undo_stack = prev_undo;
                        self.wb = new_wb;
                        self.needs_recalc = false;
                        self.sync_formula_bar_from_selection();
                        self.stats_dirty = true;
                        self.refresh_ram_usage();
                        let evals = report.as_ref().map(|r| r.evaluated_cells).unwrap_or(0);
                        let cyc = report.as_ref().map(|r| r.cycles_detected).unwrap_or(0);
                        self.status_message = format!(
                            "{} formül arka planda hesaplandı ({} ms){}",
                            evals,
                            elapsed_ms,
                            if cyc > 0 {
                                format!(" — {} döngüsel başvuru!", cyc)
                            } else {
                                String::new()
                            }
                        );
                    }
                }
                BgTaskResult::SortComplete {
                    wb,
                    keys_desc,
                    cancelled,
                    elapsed_ms,
                } => {
                    self.bg_progress = None;
                    if cancelled || wb.is_none() {
                        self.status_message =
                            "Sıralama güvenli biçimde iptal edildi — verileriniz korundu"
                                .to_string();
                    } else if let Some(mut new_wb) = wb {
                        let mut prev_undo = std::mem::take(&mut self.wb.undo_stack);
                        if let Some(sort_act) = new_wb.undo_stack.pop_undo() {
                            prev_undo.push(sort_act);
                        }
                        new_wb.undo_stack = prev_undo;
                        self.wb = new_wb;
                        self.last_paste_ctx = None;
                        self.smart_paste_menu_open = false;
                        self.cached_row_metrics = None;
                        self.cached_cf = None;
                        self.needs_recalc =
                            self.settings.calc_mode == crate::persistence::CalcMode::Manual;
                        self.sync_formula_bar_from_selection();
                        self.stats_dirty = true;
                        self.refresh_ram_usage();
                        self.status_message = format!(
                            "{} sıralandı ({} ms)",
                            keys_desc, elapsed_ms
                        );
                    }
                }
            }
            ctx.request_repaint();
        }

        while let Ok(uev) = self.update_rx.try_recv() {
            match uev {
                UpdateEvent::UpToDate => {
                    self.update_status =
                        format!("Güncel sürüm kullanıyorsunuz (v{})", crate::updater::CURRENT_VERSION);
                }
                UpdateEvent::Available(info) => {
                    self.update_status = format!("Yeni sürüm mevcut: v{}", info.version);
                    self.status_message = format!("Yeni sürüm hazır: v{} — Güncellemek için üst bardan tıklayın", info.version);
                    self.available_update = Some(info);
                    self.update_modal_open = true;
                }
                UpdateEvent::Error(e) => {
                    self.update_status = e;
                }
                UpdateEvent::InstallerLaunched => {
                    self.updating_now = false;
                    if self.wb.has_unsaved_changes() {
                        let _ = crate::persistence::save_autorecover_snapshot(&self.wb);
                        self.update_status =
                            "Kurulum başlatıldı — kaydedilmemiş verileriniz kurtarma yedeğine alındı; lütfen kaydedip kapatın."
                                .to_string();
                        self.status_message = self.update_status.clone();
                        self.pending_dirty_action = PendingDirtyAction::CloseApp;
                        self.confirm_close_open = true;
                    } else if !cfg!(test) {
                        crate::persistence::clear_autorecover();
                        std::process::exit(0);
                    }
                }
                UpdateEvent::DownloadFinished(new_exe) => {
                    self.updating_now = false;
                    if self.wb.has_unsaved_changes() {
                        let _ = crate::persistence::save_autorecover_snapshot(&self.wb);
                        self.update_status =
                            "Güncelleme indirildi — kaydedilmemiş verileriniz kurtarma yedeğine alındı; kaydedip yeniden başlatın."
                                .to_string();
                        self.status_message = self.update_status.clone();
                        self.pending_dirty_action = PendingDirtyAction::CloseApp;
                        self.confirm_close_open = true;
                    } else {
                        // Relaunch new binary and exit cleanly
                        let mut cmd = std::process::Command::new(&new_exe);
                        if let Some(ref p) = self.wb.file_path {
                            cmd.arg(p);
                        }
                        if cmd.spawn().is_ok() {
                            if !cfg!(test) {
                                crate::persistence::clear_autorecover();
                                std::process::exit(0);
                            }
                        } else {
                            self.update_status =
                                "Güncelleme indirildi — lütfen uygulamayı yeniden başlatın."
                                    .to_string();
                        }
                    }
                }
                UpdateEvent::DownloadError(e) => {
                    self.updating_now = false;
                    self.update_status = e.clone();
                    self.status_message = format!("Güncelleme başarısız: {}", e);
                }
            }
            ctx.request_repaint();
        }

        if self.last_ram_check.elapsed().as_secs() >= 2 {
            self.refresh_ram_usage();
        }
        // Kullanıcı ayarındaki dakikaya göre engellemesiz (async) Otomatik Kurtarma yedeği al:
        // Zamanlayıcı ÖNCE kontrol edilir (her karede `is_completely_blank()` taraması yapılmaz!).
        let ar_secs = (self.settings.autorecover_minutes.max(1) as u64) * 60;
        if self.settings.autorecover_enabled
            && self.last_autorecover_save.elapsed().as_secs() >= ar_secs
            && !self
                .autorecover_in_flight
                .load(std::sync::atomic::Ordering::Acquire)
        {
            self.last_autorecover_save = Instant::now();
            let cur_rev = self.workbook_change_rev();
            if cur_rev != self.last_autorecovered_rev && self.wb.has_unsaved_changes() {
                let total_rows: usize = self.wb.sheets.iter().map(|s| s.row_count).sum();
                let est_heap = self.wb.estimated_heap_bytes();
                if total_rows <= 250_000 && est_heap <= 64 * 1024 * 1024 {
                    self.last_autorecovered_rev = cur_rev;
                    let snapshot = self.wb.clone_for_snapshot();
                    let flag = std::sync::Arc::clone(&self.autorecover_in_flight);
                    flag.store(true, std::sync::atomic::Ordering::Release);
                    std::thread::spawn(move || {
                        let t0 = Instant::now();
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let _ = crate::persistence::save_autorecover_snapshot(&snapshot);
                        }));
                        crate::diagnostics::record_op_timing(
                            "autorecover",
                            t0.elapsed().as_millis(),
                            &format!("rows={total_rows}"),
                        );
                        flag.store(false, std::sync::atomic::Ordering::Release);
                    });
                }
            }
        }
    }

    // ==================== v8.9.0: VERİ DİLİMLEYİCİLERİ (SLICERS) & PIVOT GRAFİK ====================

    /// Belirtilen sütun için yeni bir etkileşimli Veri Dilimleyici (Slicer) kartı ekler.
    pub fn add_slicer_for_col(&mut self, col_index: usize) -> usize {
        let s_idx = self.wb.active_sheet;
        let sheet = &mut self.wb.sheets[s_idx];
        let col = col_index.min(sheet.col_count().saturating_sub(1));
        let mut hdr = String::new();
        if sheet.row_count > 0 && col < sheet.col_count() {
            sheet.format_cell_into(
                sheet.filter.header_row.min(sheet.row_count.saturating_sub(1)),
                col,
                &self.wb.string_pool,
                &self.wb.style_table,
                &mut hdr,
            );
        }
        let title = if hdr.trim().is_empty() {
            format!("Sütun {}", col_index_to_letters(col))
        } else {
            hdr.trim().to_string()
        };
        let next_id = sheet
            .slicers
            .iter()
            .map(|s| s.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let idx = sheet.slicers.len();
        // Madde 8: Dilimleyiciyi mevcut grafik/dilimleyicilerin üstüne bindirmeden açık tuval alanına yerleştir
        let mut open_x = 340.0_f32;
        for (&(si, _), &(cx, _cy, cw, _ch)) in &self.floating_chart_layouts {
            if si == s_idx {
                open_x = open_x.max(cx + cw + 16.0);
            }
        }
        for existing in &sheet.slicers {
            open_x = open_x.max(existing.x + existing.width + 16.0);
        }
        let open_y = 28.0 + ((idx % 4) as f32 * 18.0);
        sheet.slicers.push(anvilgrid_core::SlicerSpec {
            id: next_id,
            title: title.clone(),
            col_index: col,
            selected_values: Vec::new(),
            x: open_x,
            y: open_y,
            width: 196.0,
            height: 236.0,
        });
        sheet.filter.enabled = true;
        self.show_floating_objects = true;
        self.selected_floating_obj = Some(FloatingObjId::Slicer(idx));
        self.wb.dirty = true;
        self.status_message = format!("Dilimleyici eklendi: '{}'", title);
        idx
    }

    /// Aktif sütun için yeni Veri Dilimleyici ekler (`Ekle → Dilimleyici`, `Veri → Dilimleyici`).
    pub fn add_slicer_for_active_col(&mut self) -> usize {
        let col = self.selection.anchor.col;
        self.add_slicer_for_col(col)
    }

    /// Dilimleyicide bir değer hapını açar/kapatır ve sayfa filtresini canlı günceller.
    pub fn toggle_slicer_value(&mut self, sheet_idx: usize, slicer_idx: usize, value: &str) {
        if sheet_idx >= self.wb.sheets.len()
            || slicer_idx >= self.wb.sheets[sheet_idx].slicers.len()
        {
            return;
        }
        let sel = &mut self.wb.sheets[sheet_idx].slicers[slicer_idx].selected_values;
        if let Some(pos) = sel.iter().position(|v| v == value) {
            sel.remove(pos);
        } else {
            sel.push(value.to_string());
        }
        self.sync_slicer_filter(sheet_idx, slicer_idx);
    }

    /// Dilimleyicideki tüm seçimleri temizler ve sütun filtresini kaldırır.
    pub fn clear_slicer_selection(&mut self, sheet_idx: usize, slicer_idx: usize) {
        if sheet_idx >= self.wb.sheets.len()
            || slicer_idx >= self.wb.sheets[sheet_idx].slicers.len()
        {
            return;
        }
        self.wb.sheets[sheet_idx].slicers[slicer_idx]
            .selected_values
            .clear();
        self.sync_slicer_filter(sheet_idx, slicer_idx);
    }

    /// Dilimleyici kartını siler ve ilişkili sütun filtresini temizler.
    pub fn remove_slicer(&mut self, sheet_idx: usize, slicer_idx: usize) {
        if sheet_idx >= self.wb.sheets.len()
            || slicer_idx >= self.wb.sheets[sheet_idx].slicers.len()
        {
            return;
        }
        let col_idx = self.wb.sheets[sheet_idx].slicers[slicer_idx].col_index;
        let title = self.wb.sheets[sheet_idx].slicers[slicer_idx].title.clone();
        self.wb.sheets[sheet_idx].slicers.remove(slicer_idx);
        let still_used = self.wb.sheets[sheet_idx]
            .slicers
            .iter()
            .any(|s| s.col_index == col_idx && !s.selected_values.is_empty());
        if !still_used {
            self.wb.set_column_filter(sheet_idx, col_idx, None);
            anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut self.wb, sheet_idx);
        }
        if self.selected_floating_obj == Some(FloatingObjId::Slicer(slicer_idx)) {
            self.selected_floating_obj = None;
        }
        if let Some(ref cfg) = self.active_pivot {
            if cfg.spec.source_sheet == sheet_idx {
                let _ = self.recalculate_active_pivot();
            }
        }
        self.wb.dirty = true;
        self.status_message = format!("Dilimleyici kaldırıldı: '{}'", title);
    }

    /// Dilimleyici seçimlerini sayfanın `SheetFilter` kurallarına senkronize eder.
    pub fn sync_slicer_filter(&mut self, sheet_idx: usize, slicer_idx: usize) {
        if sheet_idx >= self.wb.sheets.len()
            || slicer_idx >= self.wb.sheets[sheet_idx].slicers.len()
        {
            return;
        }
        let col_idx = self.wb.sheets[sheet_idx].slicers[slicer_idx].col_index;
        let selected = self.wb.sheets[sheet_idx].slicers[slicer_idx]
            .selected_values
            .clone();
        self.wb.sheets[sheet_idx].filter.enabled = true;
        if selected.is_empty() {
            self.wb.set_column_filter(sheet_idx, col_idx, None);
        } else {
            let mut allowed = AHashSet::with_capacity(selected.len());
            let mut include_blanks = false;
            for v in &selected {
                if v == "(Boş)" {
                    include_blanks = true;
                } else {
                    allowed.insert(v.clone());
                }
            }
            self.wb.set_column_filter(
                sheet_idx,
                col_idx,
                Some(anvilgrid_core::ColumnFilterRule {
                    allowed_values: Some(allowed),
                    include_blanks,
                    condition: None,
                }),
            );
        }
        anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut self.wb, sheet_idx);
        if let Some(ref cfg) = self.active_pivot {
            if cfg.spec.source_sheet == sheet_idx {
                let _ = self.recalculate_active_pivot();
            }
        }
        self.scroll_y = 0.0;
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.wb.dirty = true;
    }

    /// Aktif Özet Tablo (Pivot) sayfasına canlı bağlı Pivot Grafik (`linked_pivot: true`) ekler.
    pub fn add_pivot_chart(&mut self, kind: ChartKind) -> Result<usize, String> {
        let valid = self
            .active_pivot
            .as_ref()
            .map(|c| c.target_sheet < self.wb.sheets.len() && c.spec.source_sheet < self.wb.sheets.len())
            .unwrap_or(false);
        if !valid {
            // Henüz Pivot yoksa aktif sayfadan hızlıca oluştur
            let was_open = self.pivot_panel_open;
            self.pivot_panel_open = false;
            self.open_or_toggle_pivot_panel();
            if !was_open {
                // Panel açık kalsın ki kullanıcı hemen alanları görebilsin
                self.pivot_panel_open = true;
            }
        }
        let Some(cfg) = self.active_pivot.clone() else {
            return Err("Önce bir Özet Tablo (Pivot) oluşturun".to_string());
        };
        let tgt = cfg.target_sheet;
        if tgt >= self.wb.sheets.len() {
            return Err("Özet Tablo sayfası bulunamadı".to_string());
        }
        // Madde 8: Pivot Grafik için açıklayıcı başlık (`"{row_col} bazında {val_col}"`) üret
        let mut row_hdr = String::new();
        let mut val_hdr = String::new();
        if cfg.spec.source_sheet < self.wb.sheets.len() {
            let src = &self.wb.sheets[cfg.spec.source_sheet];
            if src.row_count > 0 && cfg.spec.row_col < src.col_count() {
                src.format_cell_into(0, cfg.spec.row_col, &self.wb.string_pool, &self.wb.style_table, &mut row_hdr);
            }
            if src.row_count > 0 && cfg.spec.val_col < src.col_count() {
                src.format_cell_into(0, cfg.spec.val_col, &self.wb.string_pool, &self.wb.style_table, &mut val_hdr);
            }
        }
        let r_lbl = if row_hdr.trim().is_empty() {
            format!("Sütun {}", col_index_to_letters(cfg.spec.row_col))
        } else {
            row_hdr.trim().to_string()
        };
        let v_lbl = if val_hdr.trim().is_empty() {
            format!("Sütun {}", col_index_to_letters(cfg.spec.val_col))
        } else {
            val_hdr.trim().to_string()
        };
        let sheet = &mut self.wb.sheets[tgt];
        let val_col = if sheet.col_count() > 1 { 1 } else { 0 };
        let r1 = sheet.row_count.saturating_sub(2).max(1);
        let chart_idx = sheet.charts.len();
        let title = format!("{} bazında {}", r_lbl, v_lbl);
        sheet.charts.push(anvilgrid_core::ChartSpec {
            title,
            kind,
            label_col: 0,
            value_col: val_col,
            r0: 1,
            r1,
            linked_pivot: true,
        });
        let off = (chart_idx % 4) as f32 * 24.0;
        self.floating_chart_layouts
            .insert((tgt, chart_idx), (320.0 + off, 24.0 + off, 380.0, 250.0));
        self.wb.active_sheet = tgt;
        self.show_floating_objects = true;
        self.selected_floating_obj = Some(FloatingObjId::Chart(chart_idx));
        self.wb.dirty = true;
        self.sync_formula_bar_from_selection();
        self.status_message = "Canlı Pivot Grafik eklendi (özet tablo değiştikçe otomatik güncellenir)".to_string();
        Ok(chart_idx)
    }

    // ==================== v8.9.0: FORMÜL DEĞERLENDİRME & İZLEME PENCERESİ ====================

    /// Etkin hücre için adım adım Formül Değerlendirme penceresini açar.
    pub fn open_formula_eval_dialog(&mut self) {
        let s_idx = self.wb.active_sheet;
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
        let full_precision = self.formula_eval_dialog.full_precision;
        let trace = anvilgrid_formula::build_formula_eval_trace_with_precision(
            &self.wb,
            s_idx,
            pr,
            col,
            self.turkish_formulas,
            full_precision,
        );
        self.formula_eval_dialog = FormulaEvalDialogState {
            open: true,
            sheet_idx: s_idx,
            row: pr,
            col,
            step_index: 0,
            full_precision,
            trace: Some(trace),
        };
    }

    /// Formül Değerlendirme penceresinde hassasiyet modunu değiştirir (`Hücre biçimi` ↔ `Tam hassasiyet`).
    pub fn set_formula_eval_precision(&mut self, full_precision: bool) {
        if self.formula_eval_dialog.full_precision == full_precision
            && self.formula_eval_dialog.trace.is_some()
        {
            return;
        }
        self.formula_eval_dialog.full_precision = full_precision;
        let s_idx = self.formula_eval_dialog.sheet_idx;
        let r = self.formula_eval_dialog.row;
        let c = self.formula_eval_dialog.col;
        let trace = anvilgrid_formula::build_formula_eval_trace_with_precision(
            &self.wb,
            s_idx,
            r,
            c,
            self.turkish_formulas,
            full_precision,
        );
        let max_step = trace.steps.len().saturating_sub(1);
        self.formula_eval_dialog.step_index = self.formula_eval_dialog.step_index.min(max_step);
        self.formula_eval_dialog.trace = Some(trace);
    }

    /// Formül Değerlendirme penceresinde bir adım ileri gider.
    pub fn step_formula_eval(&mut self) {
        if let Some(ref tr) = self.formula_eval_dialog.trace {
            if self.formula_eval_dialog.step_index + 1 < tr.steps.len() {
                self.formula_eval_dialog.step_index += 1;
            }
        }
    }

    /// Formül Değerlendirme izini başa alır ve güncel hücre değerleriyle yeniden kurar.
    pub fn reset_formula_eval(&mut self) {
        let s_idx = self.formula_eval_dialog.sheet_idx;
        let r = self.formula_eval_dialog.row;
        let c = self.formula_eval_dialog.col;
        let full_precision = self.formula_eval_dialog.full_precision;
        let trace = anvilgrid_formula::build_formula_eval_trace_with_precision(
            &self.wb,
            s_idx,
            r,
            c,
            self.turkish_formulas,
            full_precision,
        );
        self.formula_eval_dialog.step_index = 0;
        self.formula_eval_dialog.trace = Some(trace);
    }

    /// Etkin hücreyi İzleme Penceresi (`watch_cells`) listesine ekler ve pencereyi açar.
    pub fn add_active_cell_to_watch(&mut self) {
        let s_idx = self.wb.active_sheet;
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
        let already = self
            .watch_cells
            .iter()
            .any(|e| e.sheet_idx == s_idx && e.row == pr as u32 && e.col == col as u32);
        if !already {
            self.watch_cells
                .push(WatchEntry::new(s_idx, pr as u32, col as u32));
            self.status_message = format!(
                "İzlemeye eklendi: {}!{}{}",
                self.wb.sheets[s_idx].name,
                col_index_to_letters(col),
                pr + 1
            );
        }
        self.watch_window_open = true;
    }

    /// Belirtilen izleme girdisinin özel etiketini günceller.
    #[cfg(test)]
    pub fn set_watch_label(&mut self, idx: usize, label: impl Into<String>) {
        if let Some(entry) = self.watch_cells.get_mut(idx) {
            entry.label = label.into();
        }
    }

    /// Belirtilen izleme girdisini listeden kaldırır.
    pub fn remove_watch_cell(&mut self, idx: usize) {
        if idx < self.watch_cells.len() {
            self.watch_cells.remove(idx);
        }
    }

    /// Etkin hücrede tetiklenmiş aktif koşullu biçimlendirme kurallarının erişilebilir açıklamasını döndürür (önbellekli).
    pub fn active_cell_cf_description_cached(&mut self) -> Option<String> {
        let s_idx = self.wb.active_sheet;
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let (pr, has_rule) = {
            let sheet = self.wb.sheets.get(s_idx)?;
            if sheet.cond_formats.is_empty() {
                return None;
            }
            let pr = sheet.visual_to_physical_row(vr);
            let hr = sheet.cond_formats.iter().any(|r| r.contains(pr, col));
            (pr, hr)
        };
        if !has_rule {
            return None;
        }
        let cache = self.get_or_build_cf_cache(s_idx)?;
        let sheet = self.wb.sheets.get(s_idx)?;
        let num_val = sheet.columns.get(col).and_then(|c| c.get_numeric(pr));
        let mut buf = String::with_capacity(64);
        sheet.format_cell_into(pr, col, &self.wb.string_pool, &self.wb.style_table, &mut buf);
        let mut vis = cache.evaluate_cell(sheet, pr, col, num_val, &buf);
        for (r_idx, rule) in sheet.cond_formats.iter().enumerate() {
            if let anvilgrid_core::CondFormatKind::Formula(ref raw) = rule.kind {
                let canon = anvilgrid_formula::normalize_cf_formula(raw);
                if rule.contains(pr, col)
                    && anvilgrid_formula::evaluate_cf_formula_canonical(
                        &self.wb, s_idx, &canon, rule.r0, rule.c0, pr, col,
                    )
                {
                    if r_idx < 32 {
                        vis.matched_mask |= 1u32 << r_idx;
                    }
                }
            }
        }
        if vis.matched_mask == 0 {
            return None;
        }
        let mut parts = Vec::new();
        for (idx, rule) in sheet.cond_formats.iter().enumerate() {
            if idx < 32 && (vis.matched_mask & (1u32 << idx)) != 0 {
                parts.push(rule.accessible_description(&vis));
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" | "))
        }
    }

    /// Etkin hücrede tetiklenmiş aktif koşullu biçimlendirme kurallarının erişilebilir açıklamasını döndürür.
    #[allow(dead_code)]
    pub fn active_cell_cf_description(&self) -> Option<String> {
        let s_idx = self.wb.active_sheet;
        let sheet = self.wb.sheets.get(s_idx)?;
        if sheet.cond_formats.is_empty() {
            return None;
        }
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let pr = sheet.visual_to_physical_row(vr);
        if !sheet.cond_formats.iter().any(|r| r.contains(pr, col)) {
            return None;
        }
        let cache = anvilgrid_core::CondFormatCache::build(
            sheet,
            &self.wb.string_pool,
            &self.wb.style_table,
        );
        let num_val = sheet.columns.get(col).and_then(|c| c.get_numeric(pr));
        let mut buf = String::with_capacity(64);
        sheet.format_cell_into(pr, col, &self.wb.string_pool, &self.wb.style_table, &mut buf);
        let mut vis = cache.evaluate_cell(sheet, pr, col, num_val, &buf);
        for (r_idx, rule) in sheet.cond_formats.iter().enumerate() {
            if let anvilgrid_core::CondFormatKind::Formula(ref raw) = rule.kind {
                let canon = anvilgrid_formula::normalize_cf_formula(raw);
                if rule.contains(pr, col)
                    && anvilgrid_formula::evaluate_cf_formula_canonical(
                        &self.wb, s_idx, &canon, rule.r0, rule.c0, pr, col,
                    )
                {
                    if r_idx < 32 {
                        vis.matched_mask |= 1u32 << r_idx;
                    }
                }
            }
        }
        if vis.matched_mask == 0 {
            return None;
        }
        let mut parts = Vec::new();
        for (idx, rule) in sheet.cond_formats.iter().enumerate() {
            if idx < 32 && (vis.matched_mask & (1u32 << idx)) != 0 {
                parts.push(rule.accessible_description(&vis));
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" | "))
        }
    }

    // ==================== v8.9.0: KOŞULLU BİÇİMLENDİRME KURAL YÖNETİCİSİ ====================

    /// Koşullu Biçimlendirme Kural Yöneticisi penceresini açar.
    pub fn open_cf_manager(&mut self) {
        self.cf_manager_dialog.editing_idx = None;
        self.cf_manager_dialog.open = true;
    }

    /// Formülle Kural Ekle modunda Koşullu Biçimlendirme penceresini açar.
    pub fn open_cf_formula_dialog(&mut self) {
        let (r0, _, c0, _) = self.selection.normalized();
        let s_idx = self.wb.active_sheet;
        let pr0 = self.wb.sheets[s_idx].visual_to_physical_row(r0);
        self.cond_fmt_dialog.kind_idx = 8; // Formül tabanlı kural
        self.cond_fmt_dialog.val1 = format!("=${}{}>1000", col_index_to_letters(c0), pr0 + 1);
        self.cond_fmt_dialog.open = true;
    }

    /// Koşullu biçimlendirme kuralının önceliğini bir üst sıraya taşır.
    pub fn move_cf_rule_up(&mut self, idx: usize) {
        let s_idx = self.wb.active_sheet;
        let rules = &mut self.wb.sheets[s_idx].cond_formats;
        if idx > 0 && idx < rules.len() {
            rules.swap(idx, idx - 1);
            self.wb.dirty = true;
        }
    }

    /// Koşullu biçimlendirme kuralının önceliğini bir alt sıraya taşır.
    pub fn move_cf_rule_down(&mut self, idx: usize) {
        let s_idx = self.wb.active_sheet;
        let rules = &mut self.wb.sheets[s_idx].cond_formats;
        if idx + 1 < rules.len() {
            rules.swap(idx, idx + 1);
            self.wb.dirty = true;
        }
    }

    /// Koşullu biçimlendirme kuralını siler.
    pub fn delete_cf_rule(&mut self, idx: usize) {
        let s_idx = self.wb.active_sheet;
        let rules = &mut self.wb.sheets[s_idx].cond_formats;
        if idx < rules.len() {
            rules.remove(idx);
            self.wb.dirty = true;
        }
    }

    // ==================== v8.9.0: SENARYO YÖNETİCİSİ & VERİ TABLOSU ====================

    /// Senaryo Yöneticisi penceresini aktif seçimdeki hücrelerle açar.
    pub fn open_scenario_manager(&mut self) {
        let s_idx = self.wb.active_sheet;
        let (r0, r1, c0, c1) = self.selection.normalized();
        let mut entries = Vec::new();
        let mut buf = String::new();
        let end_r = r1.min(r0 + 15);
        let end_c = c1.min(c0 + 5);
        for vr in r0..=end_r {
            let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
            for c in c0..=end_c {
                self.wb.sheets[s_idx].format_cell_into(
                    pr,
                    c,
                    &self.wb.string_pool,
                    &self.wb.style_table,
                    &mut buf,
                );
                entries.push((pr as u32, c as u32, buf.clone()));
            }
        }
        self.scenario_dialog.change_entries = entries;
        if self.scenario_dialog.new_name.trim().is_empty() {
            self.scenario_dialog.new_name = match self.wb.sheets[s_idx].scenarios.len() {
                0 => "Baz".to_string(),
                1 => "İyimser".to_string(),
                2 => "Kötümser".to_string(),
                n => format!("Senaryo {}", n + 1),
            };
        }
        self.scenario_dialog.error_msg.clear();
        self.scenario_dialog.open = true;
    }

    /// Aktif sayfaya adlandırılmış bir senaryo kaydeder (aynı ad varsa günceller).
    pub fn save_scenario(
        &mut self,
        name: String,
        changes: Vec<(u32, u32, String)>,
    ) -> Result<(), String> {
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            return Err("Senaryo adı boş olamaz".to_string());
        }
        if changes.is_empty() {
            return Err("En az bir değişen hücre belirtilmelidir".to_string());
        }
        let s_idx = self.wb.active_sheet;
        let scenarios = &mut self.wb.sheets[s_idx].scenarios;
        if let Some(existing) = scenarios.iter_mut().find(|sc| sc.name.eq_ignore_ascii_case(&trimmed)) {
            existing.changes = changes;
        } else {
            scenarios.push(anvilgrid_core::ScenarioSpec {
                name: trimmed.clone(),
                changes,
            });
        }
        self.wb.dirty = true;
        self.status_message = format!("Senaryo kaydedildi: '{}'", trimmed);
        Ok(())
    }

    /// Kayıtlı bir senaryonun değerlerini aktif sayfaya uygular (sayfa/hücre koruması ve `Ctrl+Z` destekli!)
    /// ve formülleri canlı yeniden hesaplar.
    pub fn apply_scenario(&mut self, scenario_idx: usize) -> Result<(), String> {
        let s_idx = self.wb.active_sheet;
        let Some(spec) = self.wb.sheets[s_idx].scenarios.get(scenario_idx).cloned() else {
            return Err("Senaryo bulunamadı".to_string());
        };
        for &(r, c, _) in &spec.changes {
            if self.wb.is_cell_locked(s_idx, r as usize, c as usize) {
                let msg = "Sayfa korumalı! Kilitli hücreleri etkileyen senaryo uygulanamadı (Gözden Geçir → Korumayı Kaldır).".to_string();
                self.status_message = msg.clone();
                return Err(msg);
            }
        }
        let mut undo_changes = Vec::with_capacity(spec.changes.len());
        for (r, c, raw) in &spec.changes {
            let ru = *r as usize;
            let cu = *c as usize;
            let old_val = self.wb.sheets[s_idx].get_cell(ru, cu, &self.wb.string_pool);
            let old_sid = self.wb.sheets[s_idx].get_style_id(ru, cu);
            let old_f = self.wb.sheets[s_idx].formulas.remove(&(*r, *c));
            let val = parse_scenario_cell_value(raw);
            self.wb.sheets[s_idx].set_cell_raw(ru, cu, val.clone(), &mut self.wb.string_pool);
            undo_changes.push((ru, cu, old_val, val, old_sid, old_sid, old_f, None));
        }
        if !undo_changes.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes: undo_changes,
                });
        }
        self.wb.sheets[s_idx].finalize_dimensions();
        anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.wb.dirty = true;
        self.status_message = format!("Senaryo uygulandı: '{}' (Ctrl+Z ile geri alınabilir)", spec.name);
        Ok(())
    }

    /// Tüm kayıtlı senaryoları yan yana karşılaştıran yeni bir `"Senaryo Özeti"` sayfası oluşturur.
    pub fn create_scenario_summary_sheet(
        &mut self,
        result_cells: &[(u32, u32)],
    ) -> Result<usize, String> {
        let s_idx = self.wb.active_sheet;
        let scenarios = self.wb.sheets[s_idx].scenarios.clone();
        if scenarios.is_empty() {
            return Err("Özet rapor için önce en az bir senaryo kaydedin".to_string());
        }

        // Tüm senaryolardaki benzersiz değişen hücreleri topla
        let mut changing_cells: Vec<(u32, u32)> = Vec::new();
        for sc in &scenarios {
            for &(r, c, _) in &sc.changes {
                if !changing_cells.contains(&(r, c)) {
                    changing_cells.push((r, c));
                }
            }
        }
        changing_cells.sort_unstable();

        // Sonuç hücreleri belirtilmediyse sayfadaki formül hücrelerinden ilk 10'unu otomatik al
        let mut res_cells: Vec<(u32, u32)> = result_cells.to_vec();
        if res_cells.is_empty() {
            let mut fkeys: Vec<(u32, u32)> =
                self.wb.sheets[s_idx].formulas.keys().copied().collect();
            fkeys.sort_unstable();
            fkeys.truncate(10);
            res_cells = fkeys;
        }

        // Orijinal değerleri yedekle (özet oluşturma kaynak sayfayı bozmaz!)
        let orig_changing: Vec<((u32, u32), CellValue)> = changing_cells
            .iter()
            .map(|&(r, c)| {
                (
                    (r, c),
                    self.wb.sheets[s_idx].get_cell(r as usize, c as usize, &self.wb.string_pool),
                )
            })
            .collect();

        let read_fmt = |wb: &Workbook, r: u32, c: u32| -> String {
            let mut b = String::new();
            wb.sheets[s_idx].format_cell_into(
                r as usize,
                c as usize,
                &wb.string_pool,
                &wb.style_table,
                &mut b,
            );
            b
        };

        let cur_changing_vals: Vec<String> = changing_cells
            .iter()
            .map(|&(r, c)| read_fmt(&self.wb, r, c))
            .collect();
        let cur_result_vals: Vec<String> = res_cells
            .iter()
            .map(|&(r, c)| read_fmt(&self.wb, r, c))
            .collect();

        // Her senaryoyu geçici olarak uygula ve sonuçları yakala
        let mut sc_changing_cols: Vec<Vec<String>> = Vec::with_capacity(scenarios.len());
        let mut sc_result_cols: Vec<Vec<String>> = Vec::with_capacity(scenarios.len());
        for sc in &scenarios {
            // Önce orijinalleri yükle, sonra bu senaryonun farklarını uygula
            for &((r, c), ref orig) in &orig_changing {
                self.wb.sheets[s_idx].set_cell_raw(
                    r as usize,
                    c as usize,
                    orig.clone(),
                    &mut self.wb.string_pool,
                );
            }
            for (r, c, raw) in &sc.changes {
                self.wb.sheets[s_idx].set_cell_raw(
                    *r as usize,
                    *c as usize,
                    parse_scenario_cell_value(raw),
                    &mut self.wb.string_pool,
                );
            }
            anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
            sc_changing_cols.push(
                changing_cells
                    .iter()
                    .map(|&(r, c)| read_fmt(&self.wb, r, c))
                    .collect(),
            );
            sc_result_cols.push(
                res_cells
                    .iter()
                    .map(|&(r, c)| read_fmt(&self.wb, r, c))
                    .collect(),
            );
        }

        // Orijinal değerleri geri yükle
        for ((r, c), orig) in orig_changing {
            self.wb.sheets[s_idx].set_cell_raw(
                r as usize,
                c as usize,
                orig,
                &mut self.wb.string_pool,
            );
        }
        anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);

        // G16: Yeni özet sayfası oluştur — kaynak sayfa + zaman damgası başlığı ve CANLI formüllü "Güncel Değer" sütunu!
        let src_sheet_name = self.wb.sheets[s_idx].name.clone();
        let src_sheet_prefix = anvilgrid_formula::format_sheet_prefix(&src_sheet_name);
        let timestamp = format_human_utc_timestamp();
        let _ = (&cur_changing_vals, &cur_result_vals);
        let mut name = "Senaryo Özeti".to_string();
        let mut suf = 2usize;
        while self.wb.sheets.iter().any(|s| s.name == name) {
            name = format!("Senaryo Özeti {}", suf);
            suf += 1;
        }
        let new_idx = self.wb.sheets.len();
        self.wb.sheets.push(anvilgrid_core::Sheet::new(name.clone()));

        let title_style = self.wb.style_table.intern(CellStyle {
            bold: true,
            bg_color: Some(ColorRgb::new(241, 245, 249)),
            font_color: Some(ColorRgb::new(15, 23, 42)),
            ..Default::default()
        });
        let hdr_style = self.wb.style_table.intern(CellStyle {
            bold: true,
            bg_color: Some(ColorRgb::new(33, 115, 70)),
            font_color: Some(ColorRgb::new(255, 255, 255)),
            ..Default::default()
        });
        let sec_style = self.wb.style_table.intern(CellStyle {
            bold: true,
            bg_color: Some(ColorRgb::new(232, 240, 254)),
            font_color: Some(ColorRgb::new(30, 64, 124)),
            ..Default::default()
        });

        let sh = &mut self.wb.sheets[new_idx];
        // Satır 0: Kaynak sayfa ve zaman damgası başlığı
        sh.set_cell_raw(
            0,
            0,
            CellValue::Text(format!(
                "Senaryo Özeti — Kaynak: {} | Tarih: {}",
                src_sheet_name, timestamp
            )),
            &mut self.wb.string_pool,
        );
        for c in 0..(scenarios.len() + 2) {
            sh.set_style_id(0, c, title_style);
        }

        // Satır 1: Tablo sütun başlıkları
        sh.set_cell_raw(1, 0, CellValue::Text("Hücre".into()), &mut self.wb.string_pool);
        sh.set_style_id(1, 0, hdr_style);
        sh.set_cell_raw(1, 1, CellValue::Text("Güncel Değer".into()), &mut self.wb.string_pool);
        sh.set_style_id(1, 1, hdr_style);
        for (si, sc) in scenarios.iter().enumerate() {
            sh.set_cell_raw(1, si + 2, CellValue::Text(sc.name.clone()), &mut self.wb.string_pool);
            sh.set_style_id(1, si + 2, hdr_style);
        }

        let mut row_cursor = 2usize;
        sh.set_cell_raw(
            row_cursor,
            0,
            CellValue::Text("Değişen Hücreler".into()),
            &mut self.wb.string_pool,
        );
        for c in 0..(scenarios.len() + 2) {
            sh.set_style_id(row_cursor, c, sec_style);
        }
        row_cursor += 1;

        for (i, &(r, c)) in changing_cells.iter().enumerate() {
            let ref_s = format!("{}{}", col_index_to_letters(c as usize), r + 1);
            let live_formula = format!("={}!{}", src_sheet_prefix, ref_s);
            sh.set_cell_raw(row_cursor, 0, CellValue::Text(ref_s), &mut self.wb.string_pool);
            sh.formulas.insert((row_cursor as u32, 1), live_formula);
            for (si, col_vals) in sc_changing_cols.iter().enumerate() {
                sh.set_cell_raw(
                    row_cursor,
                    si + 2,
                    parse_scenario_cell_value(&col_vals[i]),
                    &mut self.wb.string_pool,
                );
            }
            row_cursor += 1;
        }

        if !res_cells.is_empty() {
            sh.set_cell_raw(
                row_cursor,
                0,
                CellValue::Text("Sonuç Hücreleri".into()),
                &mut self.wb.string_pool,
            );
            for c in 0..(scenarios.len() + 2) {
                sh.set_style_id(row_cursor, c, sec_style);
            }
            row_cursor += 1;

            for (i, &(r, c)) in res_cells.iter().enumerate() {
                let ref_s = format!("{}{}", col_index_to_letters(c as usize), r + 1);
                let live_formula = format!("={}!{}", src_sheet_prefix, ref_s);
                sh.set_cell_raw(row_cursor, 0, CellValue::Text(ref_s), &mut self.wb.string_pool);
                sh.formulas.insert((row_cursor as u32, 1), live_formula);
                for (si, col_vals) in sc_result_cols.iter().enumerate() {
                    sh.set_cell_raw(
                        row_cursor,
                        si + 2,
                        parse_scenario_cell_value(&col_vals[i]),
                        &mut self.wb.string_pool,
                    );
                }
                row_cursor += 1;
            }
        }

        sh.freeze_rows = 2;
        sh.finalize_dimensions();
        self.wb.bump_formula_version();
        anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        let cc = self.wb.sheets[new_idx].col_count();
        for c in 0..cc {
            self.wb.sheets[new_idx].auto_fit_col(c, &self.wb.string_pool, &self.wb.style_table);
        }
        self.wb.active_sheet = new_idx;
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        self.selection = Selection::default();
        self.sync_formula_bar_from_selection();
        self.wb.dirty = true;
        self.status_message = format!("Senaryo özet raporu oluşturuldu: '{}'", name);
        Ok(new_idx)
    }

    /// Veri Tablosu (1/2 Değişkenli Duyarlılık Matrisi) penceresini açar.
    pub fn open_data_table_dialog(&mut self) {
        let s_idx = self.wb.active_sheet;
        let vr = self.selection.anchor.row;
        let col = self.selection.anchor.col;
        let pr = self.wb.sheets[s_idx].visual_to_physical_row(vr);
        if self.wb.sheets[s_idx]
            .formulas
            .contains_key(&(pr as u32, col as u32))
        {
            self.data_table_dialog.formula_cell =
                format!("{}{}", col_index_to_letters(col), pr + 1);
        }
        self.data_table_dialog.error_msg.clear();
        self.data_table_dialog.open = true;
    }

    /// 1 veya 2 değişkenli Duyarlılık Veri Tablosunu hesaplayıp sayfaya yazar; giriş hücrelerini her zaman orijinal değerine döndürür!
    pub fn execute_data_table(&mut self) -> Result<(usize, usize), String> {
        let s_idx = self.wb.active_sheet;
        let (f_r, f_c) = parse_a1_ref(self.data_table_dialog.formula_cell.trim())
            .ok_or_else(|| "Geçerli bir formül hücresi girin (ör. B5)".to_string())?;
        let (in1_r, in1_c) = parse_a1_ref(self.data_table_dialog.row_input_cell.trim())
            .ok_or_else(|| "Geçerli bir 1. giriş hücresi girin (ör. B2)".to_string())?;
        let (out_r, out_c) = parse_a1_ref(self.data_table_dialog.output_start_cell.trim())
            .ok_or_else(|| "Geçerli bir çıktı başlangıç hücresi girin (ör. D2)".to_string())?;

        if self.wb.sheets[s_idx]
            .formulas
            .contains_key(&(in1_r as u32, in1_c as u32))
        {
            return Err("1. giriş hücresi bir formül değil, ham değer hücresi olmalıdır".to_string());
        }

        let row_vals = parse_numeric_list(&self.data_table_dialog.row_values_text)?;
        if row_vals.is_empty() {
            return Err("En az bir satır giriş değeri girin (ör. 10, 20, 30)".to_string());
        }

        let two_var_info = if self.data_table_dialog.use_two_var {
            let (in2_r, in2_c) = parse_a1_ref(self.data_table_dialog.col_input_cell.trim())
                .ok_or_else(|| "Geçerli bir 2. giriş (sütun) hücresi girin (ör. B3)".to_string())?;
            if self.wb.sheets[s_idx]
                .formulas
                .contains_key(&(in2_r as u32, in2_c as u32))
            {
                return Err(
                    "2. giriş hücresi bir formül değil, ham değer hücresi olmalıdır".to_string(),
                );
            }
            let col_vals = parse_numeric_list(&self.data_table_dialog.col_values_text)?;
            if col_vals.is_empty() {
                return Err("En az bir sütun giriş değeri girin (ör. 0.05, 0.10, 0.15)".to_string());
            }
            Some((in2_r, in2_c, col_vals))
        } else {
            None
        };

        let eval_cells = if let Some((_, _, ref col_vals)) = two_var_info {
            row_vals.len().saturating_mul(col_vals.len())
        } else {
            row_vals.len()
        };
        if eval_cells > 2_500 {
            return Err(format!(
                "Veri Tablosu en fazla 2.500 değerlendirme hücresini destekler (istenen: {})",
                eval_cells
            ));
        }

        let out_r1 = out_r.saturating_add(row_vals.len());
        let out_c1 = if let Some((_, _, ref cv)) = two_var_info {
            out_c.saturating_add(cv.len())
        } else {
            out_c.saturating_add(1)
        };
        let in_output = |r: usize, c: usize| r >= out_r && r <= out_r1 && c >= out_c && c <= out_c1;
        if in_output(f_r, f_c) {
            return Err("Çıktı aralığı formül hücresiyle çakışamaz".to_string());
        }
        if in_output(in1_r, in1_c)
            || two_var_info
                .as_ref()
                .is_some_and(|&(r2, c2, _)| in_output(r2, c2))
        {
            return Err("Çıktı aralığı giriş hücreleriyle çakışamaz".to_string());
        }
        for r in out_r..=out_r1 {
            for c in out_c..=out_c1 {
                if self.wb.is_cell_locked(s_idx, r, c) {
                    return Err("Sayfa korumalı! Çıktı aralığında kilitli hücre var.".to_string());
                }
            }
        }

        // Çıktı aralığının eski durumunu tek atomik Ctrl+Z kaydı için kaydet
        let mut before_out: Vec<(usize, usize, CellValue, anvilgrid_core::StyleId, Option<String>)> =
            Vec::with_capacity((out_r1 - out_r + 1) * (out_c1 - out_c + 1));
        for r in out_r..=out_r1 {
            for c in out_c..=out_c1 {
                let old_val = if self.wb.sheets[s_idx]
                    .spill_sources
                    .contains_key(&(r as u32, c as u32))
                {
                    CellValue::Empty
                } else {
                    self.wb.sheets[s_idx].get_cell(r, c, &self.wb.string_pool)
                };
                let old_sid = self.wb.sheets[s_idx].get_style_id(r, c);
                let old_f = self.wb.sheets[s_idx]
                    .formulas
                    .get(&(r as u32, c as u32))
                    .cloned();
                before_out.push((r, c, old_val, old_sid, old_f));
            }
        }

        let orig1 = self.wb.sheets[s_idx].get_cell(in1_r, in1_c, &self.wb.string_pool);
        let orig2 = two_var_info
            .as_ref()
            .map(|&(r2, c2, _)| self.wb.sheets[s_idx].get_cell(r2, c2, &self.wb.string_pool));

        let hdr_style = self.wb.style_table.intern(CellStyle {
            bold: true,
            bg_color: Some(ColorRgb::new(33, 115, 70)),
            font_color: Some(ColorRgb::new(255, 255, 255)),
            ..Default::default()
        });
        let sub_style = self.wb.style_table.intern(CellStyle {
            bold: true,
            bg_color: Some(ColorRgb::new(232, 240, 254)),
            font_color: Some(ColorRgb::new(30, 64, 124)),
            ..Default::default()
        });

        // Önbellekli DAG'ı tek seferde hazırla; matris döngüsünde yalnızca artımlı recalculate_from kullan!
        crate::diagnostics::set_last_cmd(crate::diagnostics::CmdTag::DataTable);
        if self.wb.sheets.iter().any(|s| !s.formulas.is_empty()) {
            anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        }

        let (rows_written, cols_written) = if let Some((in2_r, in2_c, col_vals)) = two_var_info {
            let mut results: Vec<Vec<CellValue>> = Vec::with_capacity(row_vals.len());
            for &rv in &row_vals {
                let mut row_res = Vec::with_capacity(col_vals.len());
                self.wb.sheets[s_idx].set_cell_raw(
                    in1_r,
                    in1_c,
                    float_to_clean_cell(rv),
                    &mut self.wb.string_pool,
                );
                anvilgrid_formula::FormulaEngine::recalculate_from(&mut self.wb, s_idx, in1_r, in1_c);
                for &cv in &col_vals {
                    self.wb.sheets[s_idx].set_cell_raw(
                        in2_r,
                        in2_c,
                        float_to_clean_cell(cv),
                        &mut self.wb.string_pool,
                    );
                    anvilgrid_formula::FormulaEngine::recalculate_from(
                        &mut self.wb,
                        s_idx,
                        in2_r,
                        in2_c,
                    );
                    row_res.push(self.wb.sheets[s_idx].get_cell(f_r, f_c, &self.wb.string_pool));
                }
                results.push(row_res);
            }
            // Giriş hücrelerini orijinaline döndür
            self.wb.sheets[s_idx].set_cell_raw(in1_r, in1_c, orig1, &mut self.wb.string_pool);
            anvilgrid_formula::FormulaEngine::recalculate_from(&mut self.wb, s_idx, in1_r, in1_c);
            if let Some(o2) = orig2 {
                self.wb.sheets[s_idx].set_cell_raw(in2_r, in2_c, o2, &mut self.wb.string_pool);
                anvilgrid_formula::FormulaEngine::recalculate_from(
                    &mut self.wb,
                    s_idx,
                    in2_r,
                    in2_c,
                );
            }

            // Çakışan eski formülleri ve taşmaları temizle
            for r in out_r..=out_r1 {
                for c in out_c..=out_c1 {
                    self.wb.sheets[s_idx].formulas.remove(&(r as u32, c as u32));
                    self.wb.sheets[s_idx].clear_spill_for_anchor(r, c, &mut self.wb.string_pool);
                }
            }

            let sh = &mut self.wb.sheets[s_idx];
            let corner = format!(
                "{} \\ {}",
                self.data_table_dialog.row_input_cell.trim().to_uppercase(),
                self.data_table_dialog.col_input_cell.trim().to_uppercase()
            );
            sh.set_cell_raw(out_r, out_c, CellValue::Text(corner), &mut self.wb.string_pool);
            sh.set_style_id(out_r, out_c, hdr_style);
            for (j, &cv) in col_vals.iter().enumerate() {
                sh.set_cell_raw(
                    out_r,
                    out_c + 1 + j,
                    float_to_clean_cell(cv),
                    &mut self.wb.string_pool,
                );
                sh.set_style_id(out_r, out_c + 1 + j, hdr_style);
            }
            for (i, (&rv, rvals)) in row_vals.iter().zip(results.iter()).enumerate() {
                let r = out_r + 1 + i;
                sh.set_cell_raw(r, out_c, float_to_clean_cell(rv), &mut self.wb.string_pool);
                sh.set_style_id(r, out_c, sub_style);
                for (j, val) in rvals.iter().enumerate() {
                    sh.set_cell_raw(r, out_c + 1 + j, val.clone(), &mut self.wb.string_pool);
                }
            }
            (row_vals.len(), col_vals.len())
        } else {
            let mut results: Vec<CellValue> = Vec::with_capacity(row_vals.len());
            for &rv in &row_vals {
                self.wb.sheets[s_idx].set_cell_raw(
                    in1_r,
                    in1_c,
                    float_to_clean_cell(rv),
                    &mut self.wb.string_pool,
                );
                anvilgrid_formula::FormulaEngine::recalculate_from(
                    &mut self.wb,
                    s_idx,
                    in1_r,
                    in1_c,
                );
                results.push(self.wb.sheets[s_idx].get_cell(f_r, f_c, &self.wb.string_pool));
            }
            // Orijinal giriş hücresini mutlaka geri yükle
            self.wb.sheets[s_idx].set_cell_raw(in1_r, in1_c, orig1, &mut self.wb.string_pool);
            anvilgrid_formula::FormulaEngine::recalculate_from(&mut self.wb, s_idx, in1_r, in1_c);

            for r in out_r..=out_r1 {
                for c in out_c..=out_c1 {
                    self.wb.sheets[s_idx].formulas.remove(&(r as u32, c as u32));
                    self.wb.sheets[s_idx].clear_spill_for_anchor(r, c, &mut self.wb.string_pool);
                }
            }

            let sh = &mut self.wb.sheets[s_idx];
            sh.set_cell_raw(
                out_r,
                out_c,
                CellValue::Text(self.data_table_dialog.row_input_cell.trim().to_uppercase()),
                &mut self.wb.string_pool,
            );
            sh.set_style_id(out_r, out_c, hdr_style);
            sh.set_cell_raw(
                out_r,
                out_c + 1,
                CellValue::Text(self.data_table_dialog.formula_cell.trim().to_uppercase()),
                &mut self.wb.string_pool,
            );
            sh.set_style_id(out_r, out_c + 1, hdr_style);
            for (i, (&rv, val)) in row_vals.iter().zip(results.iter()).enumerate() {
                let r = out_r + 1 + i;
                sh.set_cell_raw(r, out_c, float_to_clean_cell(rv), &mut self.wb.string_pool);
                sh.set_style_id(r, out_c, sub_style);
                sh.set_cell_raw(r, out_c + 1, val.clone(), &mut self.wb.string_pool);
            }
            (row_vals.len(), 1)
        };

        self.wb.sheets[s_idx].finalize_dimensions();
        for c in out_c..=(out_c + cols_written) {
            self.wb.sheets[s_idx].auto_fit_col(c, &self.wb.string_pool, &self.wb.style_table);
        }
        let mut undo_changes = Vec::with_capacity(before_out.len());
        for (r, c, old_val, old_sid, old_f) in before_out {
            let new_val = self.wb.sheets[s_idx].get_cell(r, c, &self.wb.string_pool);
            let new_sid = self.wb.sheets[s_idx].get_style_id(r, c);
            let new_f = self.wb.sheets[s_idx]
                .formulas
                .get(&(r as u32, c as u32))
                .cloned();
            if old_val != new_val || old_sid != new_sid || old_f != new_f {
                undo_changes.push((r, c, old_val, new_val, old_sid, new_sid, old_f, new_f));
            }
        }
        if !undo_changes.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes: undo_changes,
                });
        }
        self.wb.bump_formula_version();
        self.recalc_if_needed();
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.wb.dirty = true;
        self.status_message = format!(
            "Veri Tablosu oluşturuldu ({}×{} duyarlılık matrisi) — giriş hücreleri korundu",
            rows_written, cols_written
        );
        Ok((rows_written, cols_written))
    }

    // ==================== v8.9.0: MANUEL YAZI BOYUTU UYGULAMA ====================

    /// Kullanıcının şerit kutusuna elle yazdığı yazı tipi boyutunu (`6..=72`) güvenli biçimde uygular.
    pub fn apply_font_size_text(&mut self, text: &str) -> Option<u8> {
        let trimmed = text.trim().replace(',', ".");
        let parsed = trimmed.parse::<f32>().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        let clamped = parsed.round().clamp(6.0, 72.0) as u8;
        self.apply_style_to_selection(|st| st.font_size = clamped);
        self.font_size_input = clamped.to_string();
        self.status_message = format!("Yazı boyutu {} pt yapıldı", clamped);
        Some(clamped)
    }

    // ==================== v9.0.0: VERİ ALT TOPLAM (DATA SUBTOTALS) ====================

    /// `Veri → Alt Toplam` modalını aktif sayfanın sütunlarını ve sayısal alanlarını algılayarak açar.
    pub fn open_subtotal_dialog(&mut self) {
        self.commit_edit();
        let s_idx = self.wb.active_sheet;
        let sheet = &self.wb.sheets[s_idx];
        let mut used_cols = 0usize;
        for c in 0..sheet.col_count() {
            let has_hdr = !sheet.columns[c].is_cell_empty(0);
            let has_data = (1..sheet.row_count.min(200)).any(|r| !sheet.columns[c].is_cell_empty(r));
            if has_hdr || has_data {
                used_cols = c + 1;
            }
        }
        let col_n = used_cols.max(1);
        let group_col = self.selection.anchor.col.min(col_n.saturating_sub(1));
        let mut target_cols = vec![false; col_n];
        for c in 0..col_n {
            if c == group_col {
                continue;
            }
            let has_num = (1..sheet.row_count.min(200)).any(|r| sheet.columns[c].get_numeric(r).is_some());
            if has_num {
                target_cols[c] = true;
            }
        }
        if !target_cols.iter().any(|&b| b) && col_n > 1 {
            target_cols[col_n - 1] = true;
        }
        self.subtotal_dialog.group_col = group_col;
        self.subtotal_dialog.agg_func_code = 9;
        self.subtotal_dialog.target_cols = target_cols;
        self.subtotal_dialog.replace_existing = true;
        self.subtotal_dialog.error_msg.clear();
        self.subtotal_dialog.open = true;
    }

    /// Alt toplamları uygular (sayfa koruması denetimli), mevcut sayfa/çapraz-sayfa formüllerini kaydırır,
    /// canlı `SUBTOTAL` değerlerini hesaplayıp tek adımda `Ctrl+Z` / `Ctrl+Y` anlık görüntüsü kaydeder.
    pub fn execute_apply_subtotals(&mut self) -> Result<usize, String> {
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            return Err(
                "Sayfa korumalı! Alt Toplam eklemek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string(),
            );
        }
        let targets: Vec<usize> = self
            .subtotal_dialog
            .target_cols
            .iter()
            .enumerate()
            .filter_map(|(i, &on)| if on { Some(i) } else { None })
            .collect();
        let prev_sheet = Box::new(self.wb.sheets[s_idx].clone());
        let prev_all_formulas = self.wb.snapshot_all_formulas();
        let prev_defined_names = self.wb.defined_names.clone();

        let (removed_old, inserted_positions, generated_formulas) =
            match anvilgrid_core::apply_subtotals_tracked(
                &mut self.wb,
                s_idx,
                self.subtotal_dialog.group_col,
                self.subtotal_dialog.agg_func_code,
                &targets,
                self.subtotal_dialog.replace_existing,
                false,
            ) {
                Ok(res) => res,
                Err(e) => {
                    // Hata durumunda (ör. replace_existing sonrası boş veri) orijinal sayfayı koru
                    self.wb.sheets[s_idx] = *prev_sheet;
                    return Err(e);
                }
            };

        if !removed_old.is_empty() {
            anvilgrid_formula::rewrite_workbook_formulas_on_rows_deleted(
                &mut self.wb,
                s_idx,
                &removed_old,
            );
        }
        for &pos in &inserted_positions {
            anvilgrid_formula::rewrite_workbook_formulas_on_rows_inserted(
                &mut self.wb,
                s_idx,
                pos,
                1,
            );
        }
        for (coord, formula) in generated_formulas {
            self.wb.sheets[s_idx].formulas.insert(coord, formula);
        }
        self.wb.bump_formula_version();
        self.recalc_if_needed();
        if self.wb.sheets[s_idx].filter.has_active_rules() {
            self.wb.recompute_filter(s_idx);
        }
        let after_sheet = Box::new(self.wb.sheets[s_idx].clone());
        let after_all_formulas = self.wb.snapshot_all_formulas();
        let after_defined_names = self.wb.defined_names.clone();
        self.wb
            .undo_stack
            .push(anvilgrid_core::UndoAction::ReplaceSheetSnapshot {
                sheet_idx: s_idx,
                prev_sheet,
                after_sheet,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
            });
        self.wb.undo_stack.set_last_label("Alt Toplam Ekle");
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        let count = inserted_positions.len();
        self.status_message = format!("Alt Toplam uygulandı: {} özet satırı eklendi", count);
        Ok(count)
    }

    /// Sayfadaki tüm alt toplam satırlarını kaldırır (sayfa koruması denetimli), mevcut formülleri satır
    /// silmeye göre kaydırır, tek adımda `Ctrl+Z` / `Ctrl+Y` anlık görüntüsü kaydeder ve yeniden hesaplar.
    pub fn execute_remove_subtotals(&mut self) -> usize {
        let s_idx = self.wb.active_sheet;
        if self.wb.sheets[s_idx].protected {
            self.status_message =
                "Sayfa korumalı! Alt Toplamları kaldırmak için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return 0;
        }
        let prev_sheet = Box::new(self.wb.sheets[s_idx].clone());
        let prev_all_formulas = self.wb.snapshot_all_formulas();
        let prev_defined_names = self.wb.defined_names.clone();

        let deleted_rows = anvilgrid_core::remove_subtotals_tracked(&mut self.wb, s_idx);
        let removed = deleted_rows.len();
        if removed > 0 {
            anvilgrid_formula::rewrite_workbook_formulas_on_rows_deleted(
                &mut self.wb,
                s_idx,
                &deleted_rows,
            );
            self.wb.bump_formula_version();
            self.recalc_if_needed();
            if self.wb.sheets[s_idx].filter.has_active_rules() {
                self.wb.recompute_filter(s_idx);
            }
            let after_sheet = Box::new(self.wb.sheets[s_idx].clone());
            let after_all_formulas = self.wb.snapshot_all_formulas();
            let after_defined_names = self.wb.defined_names.clone();
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::ReplaceSheetSnapshot {
                    sheet_idx: s_idx,
                    prev_sheet,
                    after_sheet,
                    prev_all_formulas,
                    after_all_formulas,
                    prev_defined_names,
                    after_defined_names,
                });
            self.wb.undo_stack.set_last_label("Alt Toplamları Kaldır");
        }
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.status_message = if removed > 0 {
            format!("{} alt toplam satırı kaldırıldı", removed)
        } else {
            "Kaldırılacak alt toplam satırı bulunamadı".to_string()
        };
        removed
    }

    // ==================== v9.4.0 AŞAMA C: MUHASEBE, VERİ VE KULLANIM KOLAYLIĞI ====================

    /// Formül Korumasını açar/kapatır ve `settings.json`'a kalıcı kaydeder.
    pub fn toggle_formula_overwrite_guard(&mut self) {
        self.formula_overwrite_guard = !self.formula_overwrite_guard;
        self.settings.formula_overwrite_guard = self.formula_overwrite_guard;
        crate::persistence::save_settings(&self.settings);
        self.status_message = if self.formula_overwrite_guard {
            "Formül Koruması açıldı — formül hücreleri yanlışlıkla değiştirilmeye karşı korunuyor"
                .to_string()
        } else {
            "Formül Koruması kapatıldı".to_string()
        };
    }

    /// Aktif satır & sütun çapraz odak vurgusunu açar/kapatır ve `settings.json`'a kaydeder.
    pub fn toggle_crosshair_highlight(&mut self) {
        self.highlight_active_crosshair = !self.highlight_active_crosshair;
        self.settings.highlight_active_crosshair = self.highlight_active_crosshair;
        if !cfg!(test) {
            crate::persistence::save_settings(&self.settings);
        }
        self.status_message = if self.highlight_active_crosshair {
            "Aktif satır ve sütun çapraz odak vurgusu açıldı".to_string()
        } else {
            "Çapraz odak vurgusu kapatıldı".to_string()
        };
    }

    /// QAT (Hızlı Erişim Araç Çubuğu) üzerinde bir kısayolu sabitler veya kaldırır ve kaydeder.
    pub fn toggle_qat_pin(&mut self, action_id: &str) {
        if let Some(pos) = self
            .settings
            .pinned_qat_actions
            .iter()
            .position(|a| a == action_id)
        {
            self.settings.pinned_qat_actions.remove(pos);
        } else {
            self.settings
                .pinned_qat_actions
                .push(action_id.to_string());
        }
        crate::persistence::save_settings(&self.settings);
    }

    /// Sabitlenmiş bir QAT komutunu çalıştırır.
    pub fn execute_qat_action(&mut self, action_id: &str) {
        let s_idx = self.wb.active_sheet;
        let active_col = self.selection.anchor.col;
        match action_id {
            "auto_sum" => {
                self.insert_quick_aggregate("SUM");
                self.wb.undo_stack.set_last_label("Otomatik Toplam");
            }
            "average" => {
                self.insert_quick_aggregate("AVERAGE");
                self.wb.undo_stack.set_last_label("Ortalama");
            }
            "format_painter" => {
                if self.format_painter_style.is_some() {
                    self.format_painter_style = None;
                    self.status_message = "Biçim Boyacısı kapatıldı".to_string();
                } else {
                    self.format_painter_style = Some(self.active_cell_style());
                    self.status_message =
                        "Biçim Boyacısı etkin — biçimi uygulamak için hedef hücreye tıklayın"
                            .to_string();
                }
            }
            "format_cells" => self.open_format_cells_dialog(),
            "sort_asc" => self.sort_active_sheet(&[(active_col, true)], None),
            "autofilter" => self.wb.toggle_autofilter(s_idx),
            "formula_guard" => self.toggle_formula_overwrite_guard(),
            "compare_sheets" => self.open_compare_sheets_dialog(),
            "vat_tevkifat" => self.open_vat_tevkifat_dialog(),
            "export_pdf" => self.export_pdf_report_dialog(false),
            "recalc_now" => self.trigger_recalculate_all(),
            _ => {}
        }
    }

    /// Borç / Alacak Bakiye penceresini sütun başlıklarını otomatik algılayarak açar.
    pub fn open_debit_credit_dialog(&mut self) {
        self.commit_edit();
        let s_idx = self.wb.active_sheet;
        let sheet = &self.wb.sheets[s_idx];
        let mut debit_col: Option<usize> = None;
        let mut credit_col: Option<usize> = None;
        let mut balance_col: Option<usize> = None;
        let mut buf = String::new();
        for c in 0..sheet.col_count().min(64) {
            buf.clear();
            sheet.format_cell_into(0, c, &self.wb.string_pool, &self.wb.style_table, &mut buf);
            let low = anvilgrid_core::lower_tr_str(buf.trim());
            if debit_col.is_none()
                && (low.contains("borç") || low.contains("borc") || low.contains("debit") || low == "gider")
            {
                debit_col = Some(c);
            } else if credit_col.is_none()
                && (low.contains("alacak") || low.contains("credit") || low == "gelir")
            {
                credit_col = Some(c);
            } else if balance_col.is_none()
                && (low.contains("bakiye") || low.contains("balance") || low.contains("kalan"))
            {
                balance_col = Some(c);
            }
        }
        let d_col = debit_col.unwrap_or(1.min(sheet.col_count().saturating_sub(1)));
        let c_col = credit_col.unwrap_or((d_col + 1).min(sheet.col_count().saturating_sub(1)));
        let b_col = balance_col.unwrap_or(d_col.max(c_col) + 1);

        let mut last_data_r = 1usize;
        for r in (1..sheet.row_count).rev() {
            let has_d = d_col < sheet.col_count() && !sheet.columns[d_col].is_cell_empty(r);
            let has_c = c_col < sheet.col_count() && !sheet.columns[c_col].is_cell_empty(r);
            if has_d || has_c {
                last_data_r = r;
                break;
            }
        }

        self.debit_credit_dialog.debit_col = d_col;
        self.debit_credit_dialog.credit_col = c_col;
        self.debit_credit_dialog.balance_col = b_col;
        self.debit_credit_dialog.start_row = 1;
        self.debit_credit_dialog.end_row = last_data_r.max(1);
        self.debit_credit_dialog.error_msg.clear();
        self.debit_credit_dialog.open = true;
    }

    /// Borç / Alacak yürüyen bakiye formüllerini (`=opening + B2 - C2`, `=D2 + B3 - C3`, ...),
    /// `₺ #,##0.00` para biçimini ve isteğe bağlı Genel Toplam satırını TEK Undo kaydıyla uygular!
    pub fn apply_debit_credit_balance(&mut self) -> Result<usize, String> {
        let s_idx = self.wb.active_sheet;
        let d_col = self.debit_credit_dialog.debit_col;
        let c_col = self.debit_credit_dialog.credit_col;
        let b_col = self.debit_credit_dialog.balance_col;
        let start_r = self.debit_credit_dialog.start_row;
        let end_r = self.debit_credit_dialog.end_row;
        if d_col == c_col || b_col == d_col || b_col == c_col {
            return Err("Borç, Alacak ve Bakiye sütunları birbirinden farklı olmalıdır.".to_string());
        }
        if d_col >= 16_384 || c_col >= 16_384 || b_col >= 16_384 {
            return Err("Sütun indeksi maksimum sınır olan 16.384 (XFD) değerini aşamaz.".to_string());
        }
        if end_r < start_r {
            return Err("Bitiş satırı başlangıç satırından küçük olamaz.".to_string());
        }
        if end_r - start_r + 1 > 200_000 {
            return Err("Tek seferde en fazla 200.000 satır için Borç/Alacak bakiyesi üretilebilir.".to_string());
        }
        if self.wb.sheets[s_idx].protected {
            for r in start_r..=end_r {
                if self.wb.is_cell_locked(s_idx, r, b_col) {
                    return Err(
                        "Sayfa korumalı! Bakiye sütununda kilitli hücreler var; önce Gözden Geçir → Korumayı Kaldır kullanın."
                            .to_string(),
                    );
                }
            }
        }
        let opening = parse_text_stored_number(&self.debit_credit_dialog.opening_balance_str)
            .or_else(|| {
                let t = self.debit_credit_dialog.opening_balance_str.trim();
                if t.is_empty() {
                    Some(0.0)
                } else {
                    None
                }
            })
            .ok_or_else(|| "Açılış bakiyesi geçerli bir sayı olmalıdır (ör. 0 veya 1.500,00).".to_string())?;

        let add_total = self.debit_credit_dialog.add_grand_total;
        let max_row_needed = if add_total { end_r + 2 } else { end_r + 1 };
        let max_col_needed = d_col.max(c_col).max(b_col) + 1;
        self.wb.sheets[s_idx].ensure_dimensions(max_row_needed, max_col_needed);

        let d_let = col_index_to_letters(d_col);
        let c_let = col_index_to_letters(c_col);
        let b_let = col_index_to_letters(b_col);

        let cur_try_style = |wb: &mut Workbook, base_sid: anvilgrid_core::StyleId, bold: bool| {
            let mut st = wb.style_table.get(base_sid).clone();
            st.num_fmt = anvilgrid_core::NumberFormat::CurrencyTry;
            if bold {
                st.bold = true;
            }
            wb.style_table.intern(st)
        };

        let mut changes: Vec<(
            usize,
            usize,
            CellValue,
            CellValue,
            anvilgrid_core::StyleId,
            anvilgrid_core::StyleId,
            Option<String>,
            Option<String>,
        )> = Vec::new();

        // Başlık satırında Bakiye sütunu boşsa otomatik "Bakiye" yaz
        if start_r > 0 {
            let hdr_r = start_r - 1;
            let cur_hdr = self.wb.sheets[s_idx].get_cell(hdr_r, b_col, &self.wb.string_pool);
            if cur_hdr.is_empty() {
                let old_sid = self.wb.sheets[s_idx].get_style_id(hdr_r, b_col);
                let mut hst = self.wb.style_table.get(old_sid).clone();
                hst.bold = true;
                let new_sid = self.wb.style_table.intern(hst);
                let old_f = self.wb.sheets[s_idx].formulas.remove(&(hdr_r as u32, b_col as u32));
                let nv = CellValue::Text("Bakiye".to_string());
                self.wb.sheets[s_idx].set_cell_raw(hdr_r, b_col, nv.clone(), &mut self.wb.string_pool);
                self.wb.sheets[s_idx].set_style_id(hdr_r, b_col, new_sid);
                changes.push((hdr_r, b_col, cur_hdr, nv, old_sid, new_sid, old_f, None));
            }
        }

        let fmt_open = if (opening - opening.round()).abs() < 1e-9 {
            format!("{}", opening.round() as i64)
        } else {
            format!("{}", opening)
        };

        let mut rows_done = 0usize;
        for r in start_r..=end_r {
            let r1 = r + 1;
            // Borç ve Alacak sütunlarına ₺ #,##0.00 biçimi uygula
            for col in [d_col, c_col] {
                let old_sid = self.wb.sheets[s_idx].get_style_id(r, col);
                let new_sid = cur_try_style(&mut self.wb, old_sid, false);
                if old_sid != new_sid {
                    let v = self.wb.sheets[s_idx].get_cell(r, col, &self.wb.string_pool);
                    let f = self.wb.sheets[s_idx].formulas.get(&(r as u32, col as u32)).cloned();
                    self.wb.sheets[s_idx].set_style_id(r, col, new_sid);
                    changes.push((r, col, v.clone(), v, old_sid, new_sid, f.clone(), f));
                }
            }

            let formula = if r == start_r {
                format!("={}+{d_let}{r1}-{c_let}{r1}", fmt_open)
            } else {
                format!("={b_let}{}+{d_let}{r1}-{c_let}{r1}", r)
            };
            let old_val = self.wb.sheets[s_idx].get_cell(r, b_col, &self.wb.string_pool);
            let old_sid = self.wb.sheets[s_idx].get_style_id(r, b_col);
            let old_f = self.wb.sheets[s_idx].formulas.get(&(r as u32, b_col as u32)).cloned();
            let new_sid = cur_try_style(&mut self.wb, old_sid, false);
            self.wb.sheets[s_idx]
                .formulas
                .insert((r as u32, b_col as u32), formula.clone());
            self.wb.sheets[s_idx].set_style_id(r, b_col, new_sid);
            changes.push((r, b_col, old_val, CellValue::Empty, old_sid, new_sid, old_f, Some(formula)));
            rows_done += 1;
        }

        if add_total {
            let tot_r = end_r + 1;
            let lbl_col = if d_col > 0 { d_col - 1 } else { 0 };
            if lbl_col != d_col && lbl_col != c_col && lbl_col != b_col {
                let ov = self.wb.sheets[s_idx].get_cell(tot_r, lbl_col, &self.wb.string_pool);
                let os = self.wb.sheets[s_idx].get_style_id(tot_r, lbl_col);
                let of = self.wb.sheets[s_idx].formulas.remove(&(tot_r as u32, lbl_col as u32));
                let mut st = self.wb.style_table.get(os).clone();
                st.bold = true;
                let ns = self.wb.style_table.intern(st);
                let nv = CellValue::Text("Genel Toplam".to_string());
                self.wb.sheets[s_idx].set_cell_raw(tot_r, lbl_col, nv.clone(), &mut self.wb.string_pool);
                self.wb.sheets[s_idx].set_style_id(tot_r, lbl_col, ns);
                changes.push((tot_r, lbl_col, ov, nv, os, ns, of, None));
            }
            let sr1 = start_r + 1;
            let er1 = end_r + 1;
            let total_specs = [
                (d_col, format!("=SUM({d_let}{sr1}:{d_let}{er1})")),
                (c_col, format!("=SUM({c_let}{sr1}:{c_let}{er1})")),
                (b_col, format!("={b_let}{er1}")),
            ];
            for (col, f_str) in total_specs {
                let ov = self.wb.sheets[s_idx].get_cell(tot_r, col, &self.wb.string_pool);
                let os = self.wb.sheets[s_idx].get_style_id(tot_r, col);
                let of = self.wb.sheets[s_idx].formulas.get(&(tot_r as u32, col as u32)).cloned();
                let ns = cur_try_style(&mut self.wb, os, true);
                self.wb.sheets[s_idx].formulas.insert((tot_r as u32, col as u32), f_str.clone());
                self.wb.sheets[s_idx].set_style_id(tot_r, col, ns);
                changes.push((tot_r, col, ov, CellValue::Empty, os, ns, of, Some(f_str)));
            }
        }

        self.wb.sheets[s_idx].finalize_dimensions();
        self.wb.bump_formula_version();
        let _ = anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        if self.wb.sheets[s_idx].filter.has_active_rules() {
            self.wb.recompute_filter(s_idx);
        }
        // Hesaplanan değerleri Undo kaydının new_val alanına yaz ki Redo tutarlı olsun!
        for ch in &mut changes {
            if ch.7.is_some() {
                ch.3 = self.wb.sheets[s_idx].get_cell(ch.0, ch.1, &self.wb.string_pool);
            }
        }
        if !changes.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes,
                });
            self.wb.undo_stack.set_last_label("Borç / Alacak Bakiye");
            self.wb.dirty = true;
        }
        for col in [d_col, c_col, b_col] {
            self.wb.sheets[s_idx].auto_fit_col(col, &self.wb.string_pool, &self.wb.style_table);
        }
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.status_message = format!(
            "Borç/Alacak yürüyen bakiyesi oluşturuldu ({} satır, ₺ #,##0.00)",
            rows_done
        );
        Ok(rows_done)
    }

    /// 1-Tıkla Mükerrerleri Renklendir: seçili aralıkta (tek hücre seçiliyse tüm sütunda)
    /// `CondFormatKind::Duplicates` kuralı ekler ve tam mükerrer hücre sayısını durum çubuğunda gösterir.
    pub fn highlight_duplicates_in_selection(&mut self) -> usize {
        let s_idx = self.wb.active_sheet;
        let (r0, r1, c0, c1) = self.selection.normalized();
        let sheet = &self.wb.sheets[s_idx];
        let (pr0, pr1) = if r0 == r1 && c0 == c1 {
            // Tek hücre seçiliyse aktif sütunun tamamında tara!
            (0usize, sheet.row_count.saturating_sub(1))
        } else {
            let a = sheet.visual_to_physical_row(r0);
            let b = sheet.visual_to_physical_row(r1);
            (a.min(b), a.max(b).min(sheet.row_count.saturating_sub(1)))
        };
        let end_c = c1.min(sheet.col_count().saturating_sub(1));

        let mut freq: anvilgrid_core::AHashMap<String, usize> = anvilgrid_core::AHashMap::new();
        let mut buf = String::with_capacity(64);
        for r in pr0..=pr1 {
            for c in c0..=end_c {
                if sheet.columns[c].is_cell_empty(r) {
                    continue;
                }
                buf.clear();
                sheet.format_cell_into(r, c, &self.wb.string_pool, &self.wb.style_table, &mut buf);
                let key = anvilgrid_core::lower_tr_str(buf.trim());
                if !key.is_empty() {
                    *freq.entry(key).or_insert(0) += 1;
                }
            }
        }
        let dup_cells: usize = freq.values().filter(|&&cnt| cnt >= 2).sum();

        let new_rule = anvilgrid_core::CondFormatRule {
            r0: pr0,
            c0,
            r1: pr1,
            c1: end_c,
            kind: anvilgrid_core::CondFormatKind::Duplicates,
            fill_color: Some(ColorRgb::new(255, 199, 206)),
            text_color: Some(ColorRgb::new(156, 0, 6)),
        };
        let already = self.wb.sheets[s_idx].cond_formats.iter().any(|r| {
            r.r0 == new_rule.r0
                && r.c0 == new_rule.c0
                && r.r1 == new_rule.r1
                && r.c1 == new_rule.c1
                && matches!(r.kind, anvilgrid_core::CondFormatKind::Duplicates)
        });
        if !already {
            self.wb.sheets[s_idx].cond_formats.push(new_rule);
        }
        self.cached_cf = None;
        self.wb.dirty = true;
        self.status_message = if dup_cells > 0 {
            format!("Mükerrerler renklendirildi: {} mükerrer hücre bulundu", dup_cells)
        } else {
            "Mükerrer kuralı eklendi — bu aralıkta mükerrer kayıt bulunmadı".to_string()
        };
        dup_cells
    }

    /// İki Tablo / Sayfa Karşılaştırma penceresini açar.
    pub fn open_compare_sheets_dialog(&mut self) {
        self.commit_edit();
        let n = self.wb.sheets.len();
        self.compare_sheets_dialog.sheet_a = self.wb.active_sheet.min(n.saturating_sub(1));
        self.compare_sheets_dialog.sheet_b = if n > 1 {
            (self.wb.active_sheet + 1) % n
        } else {
            0
        };
        self.compare_sheets_dialog.open = true;
    }

    /// İki sayfayı (isteğe bağlı aralık veya anahtar sütunla) karşılaştırır ve fark listesini üretir.
    pub fn run_compare_sheets(&mut self) -> usize {
        let sa = self.compare_sheets_dialog.sheet_a;
        let sb = self.compare_sheets_dialog.sheet_b;
        if sa >= self.wb.sheets.len() || sb >= self.wb.sheets.len() {
            self.compare_sheets_dialog.status = "Geçersiz sayfa seçimi.".to_string();
            return 0;
        }
        let mut diffs = Vec::new();
        let mut only_a = 0usize;
        let mut only_b = 0usize;
        let mut changed = 0usize;

        let parse_opt_range = |raw: &str| -> Option<(usize, usize, usize, usize)> {
            let t = raw.trim();
            if t.is_empty() {
                return None;
            }
            let (p1, p2) = t.split_once(':')?;
            let (r0, c0) = parse_a1_ref(p1.trim())?;
            let (r1, c1) = parse_a1_ref(p2.trim())?;
            Some((r0.min(r1), r0.max(r1), c0.min(c1), c0.max(c1)))
        };

        let sh_a = &self.wb.sheets[sa];
        let sh_b = &self.wb.sheets[sb];
        let mut buf_a = String::with_capacity(64);
        let mut buf_b = String::with_capacity(64);

        if self.compare_sheets_dialog.use_key_col {
            let kcol = self.compare_sheets_dialog.key_col;
            let mut map_a: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
            let mut map_b: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
            let ra_bounds = parse_opt_range(&self.compare_sheets_dialog.range_a);
            let rb_bounds = parse_opt_range(&self.compare_sheets_dialog.range_b);
            let (ra0, ra1) = ra_bounds
                .map(|(r0, r1, _, _)| (r0, r1.min(sh_a.row_count.saturating_sub(1))))
                .unwrap_or((1, sh_a.row_count.saturating_sub(1)));
            let (rb0, rb1) = rb_bounds
                .map(|(r0, r1, _, _)| (r0, r1.min(sh_b.row_count.saturating_sub(1))))
                .unwrap_or((1, sh_b.row_count.saturating_sub(1)));

            if kcol < sh_a.col_count() && ra0 <= ra1 {
                for r in ra0..=ra1 {
                    if !sh_a.columns[kcol].is_cell_empty(r) {
                        buf_a.clear();
                        sh_a.format_cell_into(r, kcol, &self.wb.string_pool, &self.wb.style_table, &mut buf_a);
                        let key = buf_a.trim().to_string();
                        if !key.is_empty() {
                            map_a.entry(key).or_insert(r);
                        }
                    }
                }
            }
            if kcol < sh_b.col_count() && rb0 <= rb1 {
                for r in rb0..=rb1 {
                    if !sh_b.columns[kcol].is_cell_empty(r) {
                        buf_b.clear();
                        sh_b.format_cell_into(r, kcol, &self.wb.string_pool, &self.wb.style_table, &mut buf_b);
                        let key = buf_b.trim().to_string();
                        if !key.is_empty() {
                            map_b.entry(key).or_insert(r);
                        }
                    }
                }
            }

            let max_cols = sh_a.col_count().max(sh_b.col_count()).min(64);
            for (key, &ra) in &map_a {
                if let Some(&rb) = map_b.get(key) {
                    for c in 0..max_cols {
                        if c == kcol {
                            continue;
                        }
                        buf_a.clear();
                        if c < sh_a.col_count() && ra < sh_a.row_count && !sh_a.columns[c].is_cell_empty(ra) {
                            sh_a.format_cell_into(ra, c, &self.wb.string_pool, &self.wb.style_table, &mut buf_a);
                        }
                        buf_b.clear();
                        if c < sh_b.col_count() && rb < sh_b.row_count && !sh_b.columns[c].is_cell_empty(rb) {
                            sh_b.format_cell_into(rb, c, &self.wb.string_pool, &self.wb.style_table, &mut buf_b);
                        }
                        if buf_a != buf_b {
                            let na = if c < sh_a.col_count() && ra < sh_a.row_count {
                                sh_a.columns[c].get_numeric(ra)
                            } else {
                                None
                            };
                            let nb = if c < sh_b.col_count() && rb < sh_b.row_count {
                                sh_b.columns[c].get_numeric(rb)
                            } else {
                                None
                            };
                            changed += 1;
                            if diffs.len() < 10_000 {
                                diffs.push(SheetDiffEntry {
                                    kind: SheetDiffKind::ValueDiff,
                                    location: format!("{} / {}", key, col_index_to_letters(c)),
                                    row_a: Some(ra),
                                    row_b: Some(rb),
                                    col_a: c,
                                    col: c,
                                    val_a: buf_a.clone(),
                                    val_b: buf_b.clone(),
                                    numeric_delta: na.zip(nb).map(|(a, b)| b - a),
                                });
                            }
                        }
                    }
                } else {
                    only_a += 1;
                    if diffs.len() < 10_000 {
                        diffs.push(SheetDiffEntry {
                            kind: SheetDiffKind::OnlyInA,
                            location: format!("{} (Satır {})", key, ra + 1),
                            row_a: Some(ra),
                            row_b: None,
                            col_a: kcol,
                            col: kcol,
                            val_a: key.clone(),
                            val_b: String::new(),
                            numeric_delta: None,
                        });
                    }
                }
            }
            for (key, &rb) in &map_b {
                if !map_a.contains_key(key) {
                    only_b += 1;
                    if diffs.len() < 10_000 {
                        diffs.push(SheetDiffEntry {
                            kind: SheetDiffKind::OnlyInB,
                            location: format!("{} (Satır {})", key, rb + 1),
                            row_a: None,
                            row_b: Some(rb),
                            col_a: kcol,
                            col: kcol,
                            val_a: String::new(),
                            val_b: key.clone(),
                            numeric_delta: None,
                        });
                    }
                }
            }
        } else {
            let (ra0, ra1, ca0, ca1) = parse_opt_range(&self.compare_sheets_dialog.range_a)
                .unwrap_or((
                    0,
                    sh_a.row_count.max(sh_b.row_count).saturating_sub(1),
                    0,
                    sh_a.col_count().max(sh_b.col_count()).saturating_sub(1),
                ));
            let (rb0, rb1, cb0, cb1) = parse_opt_range(&self.compare_sheets_dialog.range_b)
                .unwrap_or((ra0, ra1, ca0, ca1));
            let rows = (ra1.saturating_sub(ra0) + 1)
                .max(rb1.saturating_sub(rb0) + 1)
                .min(50_000);
            let cols = (ca1.saturating_sub(ca0) + 1)
                .max(cb1.saturating_sub(cb0) + 1)
                .min(64);
            for dr in 0..rows {
                let ra = ra0 + dr;
                let rb = rb0 + dr;
                for dc in 0..cols {
                    let ca = ca0 + dc;
                    let cb = cb0 + dc;
                    let empty_a = ra >= sh_a.row_count || ca >= sh_a.col_count() || sh_a.columns[ca].is_cell_empty(ra);
                    let empty_b = rb >= sh_b.row_count || cb >= sh_b.col_count() || sh_b.columns[cb].is_cell_empty(rb);
                    if empty_a && empty_b {
                        continue;
                    }
                    buf_a.clear();
                    if !empty_a {
                        sh_a.format_cell_into(ra, ca, &self.wb.string_pool, &self.wb.style_table, &mut buf_a);
                    }
                    buf_b.clear();
                    if !empty_b {
                        sh_b.format_cell_into(rb, cb, &self.wb.string_pool, &self.wb.style_table, &mut buf_b);
                    }
                    if buf_a == buf_b {
                        continue;
                    }
                    let loc = format!("{}{}", col_index_to_letters(cb), rb + 1);
                    let (kind, na, nb) = if !empty_a && empty_b {
                        only_a += 1;
                        (SheetDiffKind::OnlyInA, None, None)
                    } else if empty_a && !empty_b {
                        only_b += 1;
                        (SheetDiffKind::OnlyInB, None, None)
                    } else {
                        changed += 1;
                        (
                            SheetDiffKind::ValueDiff,
                            sh_a.columns[ca].get_numeric(ra),
                            sh_b.columns[cb].get_numeric(rb),
                        )
                    };
                    if diffs.len() < 10_000 {
                        diffs.push(SheetDiffEntry {
                            kind,
                            location: loc,
                            row_a: (!empty_a).then_some(ra),
                            row_b: (!empty_b).then_some(rb),
                            col_a: ca,
                            col: cb,
                            val_a: buf_a.clone(),
                            val_b: buf_b.clone(),
                            numeric_delta: na.zip(nb).map(|(a, b)| b - a),
                        });
                    }
                }
            }
        }

        let total = only_a + only_b + changed;
        self.compare_sheets_dialog.diffs = diffs;
        self.compare_sheets_dialog.only_a_count = only_a;
        self.compare_sheets_dialog.only_b_count = only_b;
        self.compare_sheets_dialog.changed_count = changed;
        self.compare_sheets_dialog.ran = true;
        self.compare_sheets_dialog.status = if total == 0 {
            "İki tablo birebir aynı — fark bulunmadı.".to_string()
        } else {
            format!(
                "Toplam {} fark: {} yalnız A'da, {} yalnız B'de, {} farklı değer",
                total, only_a, only_b, changed
            )
        };
        self.status_message = self.compare_sheets_dialog.status.clone();
        total
    }

    /// Karşılaştırma sonucunda tespit edilen farklı hücreleri hedef sayfada (B) ve yalnız A'da olanları
    /// kaynak sayfada (A) yumuşak kehribar/gül dolgusuyla Undo destekli renklendirir!
    pub fn highlight_compare_diffs(&mut self) -> usize {
        let sa = self.compare_sheets_dialog.sheet_a;
        let sb = self.compare_sheets_dialog.sheet_b;
        if sa >= self.wb.sheets.len() || sb >= self.wb.sheets.len() {
            return 0;
        }
        let entries = self.compare_sheets_dialog.diffs.clone();
        let mut style_changes_b = Vec::new();
        let mut style_changes_a = Vec::new();
        for e in &entries {
            match e.kind {
                SheetDiffKind::ValueDiff => {
                    if let Some(rb) = e.row_b {
                        if self.wb.is_cell_locked(sb, rb, e.col) {
                            continue;
                        }
                        let fill = ColorRgb::new(254, 240, 138); // yumuşak kehribar
                        let old_sid = self.wb.sheets[sb].get_style_id(rb, e.col);
                        let mut st = self.wb.style_table.get(old_sid).clone();
                        st.bg_color = Some(fill);
                        let new_sid = self.wb.style_table.intern(st);
                        if old_sid != new_sid {
                            self.wb.sheets[sb].set_style_id(rb, e.col, new_sid);
                            style_changes_b.push((rb, e.col, old_sid, new_sid));
                        }
                    }
                }
                SheetDiffKind::OnlyInB => {
                    if let Some(rb) = e.row_b {
                        if self.wb.is_cell_locked(sb, rb, e.col) {
                            continue;
                        }
                        let fill = ColorRgb::new(254, 205, 211); // yumuşak gül
                        let old_sid = self.wb.sheets[sb].get_style_id(rb, e.col);
                        let mut st = self.wb.style_table.get(old_sid).clone();
                        st.bg_color = Some(fill);
                        let new_sid = self.wb.style_table.intern(st);
                        if old_sid != new_sid {
                            self.wb.sheets[sb].set_style_id(rb, e.col, new_sid);
                            style_changes_b.push((rb, e.col, old_sid, new_sid));
                        }
                    }
                }
                SheetDiffKind::OnlyInA => {
                    if let Some(ra) = e.row_a {
                        if self.wb.is_cell_locked(sa, ra, e.col_a) {
                            continue;
                        }
                        let fill = ColorRgb::new(254, 205, 211); // yumuşak gül
                        let old_sid = self.wb.sheets[sa].get_style_id(ra, e.col_a);
                        let mut st = self.wb.style_table.get(old_sid).clone();
                        st.bg_color = Some(fill);
                        let new_sid = self.wb.style_table.intern(st);
                        if old_sid != new_sid {
                            self.wb.sheets[sa].set_style_id(ra, e.col_a, new_sid);
                            style_changes_a.push((ra, e.col_a, old_sid, new_sid));
                        }
                    }
                }
            }
        }
        let count = style_changes_b.len() + style_changes_a.len();
        if !style_changes_a.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetStylesBatch {
                    sheet_idx: sa,
                    changes: style_changes_a,
                });
            self.wb.undo_stack.set_last_label("Farkları Renklendir (A)");
            self.wb.dirty = true;
        }
        if !style_changes_b.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetStylesBatch {
                    sheet_idx: sb,
                    changes: style_changes_b,
                });
            self.wb.undo_stack.set_last_label("Farkları Renklendir");
            self.wb.dirty = true;
        }
        self.status_message = format!("{} farklı hücre renklendirildi", count);
        count
    }

    /// Karşılaştırma fark raporunu yeni bir `"Fark Raporu"` sayfasına aktarır!
    pub fn export_compare_diffs_to_new_sheet(&mut self) -> usize {
        let entries = self.compare_sheets_dialog.diffs.clone();
        let name_a = self
            .wb
            .sheets
            .get(self.compare_sheets_dialog.sheet_a)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Sayfa A".to_string());
        let name_b = self
            .wb
            .sheets
            .get(self.compare_sheets_dialog.sheet_b)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Sayfa B".to_string());

        let mut sheet_name = "Fark Raporu".to_string();
        let mut suf = 2usize;
        while self.wb.sheets.iter().any(|s| s.name == sheet_name) {
            sheet_name = format!("Fark Raporu {}", suf);
            suf += 1;
        }
        let mut sh = anvilgrid_core::Sheet::new(sheet_name.clone());
        sh.ensure_dimensions(entries.len() + 2, 5);
        let hdr_sid = self.wb.style_table.intern(CellStyle {
            bold: true,
            bg_color: Some(ColorRgb::new(33, 115, 70)),
            font_color: Some(ColorRgb::new(255, 255, 255)),
            ..Default::default()
        });
        let headers = [
            "Durum".to_string(),
            "Konum / Anahtar".to_string(),
            format!("Kaynak ({})", name_a),
            format!("Hedef ({})", name_b),
            "Sayısal Fark (B - A)".to_string(),
        ];
        for (c, h) in headers.iter().enumerate() {
            sh.set_cell_raw(0, c, CellValue::Text(h.clone()), &mut self.wb.string_pool);
            sh.set_style_id(0, c, hdr_sid);
        }
        for (i, e) in entries.iter().enumerate() {
            let r = i + 1;
            sh.set_cell_raw(r, 0, CellValue::Text(e.kind.label_tr().to_string()), &mut self.wb.string_pool);
            sh.set_cell_raw(r, 1, CellValue::Text(e.location.clone()), &mut self.wb.string_pool);
            sh.set_cell_raw(r, 2, CellValue::Text(e.val_a.clone()), &mut self.wb.string_pool);
            sh.set_cell_raw(r, 3, CellValue::Text(e.val_b.clone()), &mut self.wb.string_pool);
            if let Some(d) = e.numeric_delta {
                sh.set_cell_raw(r, 4, float_to_clean_cell(d), &mut self.wb.string_pool);
            }
        }
        sh.finalize_dimensions();
        for c in 0..5 {
            sh.auto_fit_col(c, &self.wb.string_pool, &self.wb.style_table);
        }
        let new_idx = self.wb.sheets.len();
        self.wb.sheets.push(sh);
        self.wb.active_sheet = new_idx;
        self.wb.dirty = true;
        self.selection.set_single(0, 0);
        self.sync_formula_bar_from_selection();
        self.status_message = format!(
            "'{}' sayfası oluşturuldu ({} fark satırı)",
            sheet_name,
            entries.len()
        );
        entries.len()
    }

    /// Seçili aralıkta veya aktif sayfanın tamamında metin olarak saklanmış sayıları tarar.
    /// Aktif filtre varken `selection_only == true` yalnızca görünür (filtrelenmemiş) satırları tarar!
    pub fn scan_text_stored_numbers(&self, selection_only: bool) -> Vec<(usize, usize, String, f64)> {
        let s_idx = self.wb.active_sheet;
        let sheet = &self.wb.sheets[s_idx];
        let mut out = Vec::new();
        if sheet.row_count == 0 || sheet.col_count() == 0 {
            return out;
        }
        let mut scanned = 0usize;
        if selection_only {
            let (vr0, vr1, sc0, sc1) = self.selection.normalized();
            let vis_total = sheet.filter.visible_row_count(sheet.row_count);
            if vis_total == 0 {
                return out;
            }
            let er = vr1.min(vis_total.saturating_sub(1));
            let ec = sc1.min(sheet.col_count().saturating_sub(1));
            if vr0 > er || sc0 > ec {
                return out;
            }
            for vr in vr0..=er {
                let Some(r) = sheet.filter.physical_row(vr) else {
                    continue;
                };
                if r >= sheet.row_count {
                    continue;
                }
                for c in sc0..=ec {
                    scanned += 1;
                    if scanned > 250_000 {
                        return out;
                    }
                    if sheet.formulas.contains_key(&(r as u32, c as u32)) {
                        continue;
                    }
                    if let CellValue::Text(txt) = sheet.get_cell(r, c, &self.wb.string_pool) {
                        if let Some(num) = parse_text_stored_number(&txt) {
                            out.push((r, c, txt, num));
                        }
                    }
                }
            }
        } else {
            let max_r = sheet.row_count.saturating_sub(1);
            let max_c = sheet.col_count().saturating_sub(1);
            for r in 0..=max_r {
                for c in 0..=max_c {
                    scanned += 1;
                    if scanned > 250_000 {
                        return out;
                    }
                    if sheet.formulas.contains_key(&(r as u32, c as u32)) {
                        continue;
                    }
                    if let CellValue::Text(txt) = sheet.get_cell(r, c, &self.wb.string_pool) {
                        if let Some(num) = parse_text_stored_number(&txt) {
                            out.push((r, c, txt, num));
                        }
                    }
                }
            }
        }
        out
    }

    /// Durum çubuğu ipucu için aktif seçimdeki metin-sayı adedini hızlıca sayar.
    pub fn count_text_numbers_in_selection(&self) -> usize {
        let s_idx = self.wb.active_sheet;
        let sheet = &self.wb.sheets[s_idx];
        let (r0, r1, c0, c1) = self.selection.normalized();
        let vis_total = sheet.filter.visible_row_count(sheet.row_count);
        let end_r = r1.min(vis_total.saturating_sub(1));
        let end_c = c1.min(sheet.col_count().saturating_sub(1));
        if r0 > end_r || c0 > end_c {
            return 0;
        }
        let mut count = 0usize;
        let mut scanned = 0usize;
        for vr in r0..=end_r {
            let Some(pr) = sheet.filter.physical_row(vr) else {
                continue;
            };
            for c in c0..=end_c {
                scanned += 1;
                if scanned > 5_000 {
                    return count;
                }
                if sheet.formulas.contains_key(&(pr as u32, c as u32)) {
                    continue;
                }
                if let CellValue::Text(txt) = sheet.get_cell(pr, c, &self.wb.string_pool) {
                    if parse_text_stored_number(&txt).is_some() {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Metin Sayıları Dönüştür modalını açar ve adayları tarar.
    pub fn open_text_numbers_dialog(&mut self) {
        self.commit_edit();
        let (r0, r1, c0, c1) = self.selection.normalized();
        let multi = r1 > r0 || c1 > c0;
        self.text_numbers_dialog.scope_selection_only = multi;
        self.text_numbers_dialog.candidates = self.scan_text_stored_numbers(multi);
        if self.text_numbers_dialog.candidates.is_empty() && multi {
            // Seçimde yoksa tüm sayfayı da otomatik kontrol et
            let all = self.scan_text_stored_numbers(false);
            if !all.is_empty() {
                self.text_numbers_dialog.scope_selection_only = false;
                self.text_numbers_dialog.candidates = all;
            }
        }
        self.text_numbers_dialog.status.clear();
        self.text_numbers_dialog.open = true;
    }

    /// Tespit edilen tüm metin olarak saklanmış sayıları TEK Undo kaydında gerçek sayıya dönüştürür
    /// ve bağımlı formülleri yeniden hesaplar!
    pub fn convert_text_stored_numbers(&mut self) -> usize {
        let s_idx = self.wb.active_sheet;
        let candidates = self.scan_text_stored_numbers(self.text_numbers_dialog.scope_selection_only);
        let mut changes = Vec::with_capacity(candidates.len());
        for (r, c, raw_txt, num) in candidates {
            if self.wb.is_cell_locked(s_idx, r, c) {
                continue;
            }
            let sid = self.wb.sheets[s_idx].get_style_id(r, c);
            let old_val = CellValue::Text(raw_txt);
            let new_val = float_to_clean_cell(num);
            self.wb.sheets[s_idx].set_cell_raw(r, c, new_val.clone(), &mut self.wb.string_pool);
            changes.push((r, c, old_val, new_val, sid, sid, None, None));
        }
        let converted = changes.len();
        if !changes.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes,
                });
            self.wb.undo_stack.set_last_label("Metin Sayıları Dönüştür");
            self.wb.dirty = true;
            self.recalc_if_needed();
            self.sync_formula_bar_from_selection();
            self.stats_dirty = true;
        }
        self.text_numbers_dialog.candidates.clear();
        self.cached_text_num_count = 0;
        self.status_message = format!("{} metin hücresi gerçek sayıya dönüştürüldü", converted);
        converted
    }

    // ==================== v9.5.0 YENİ ÖZELLİKLER ====================

    /// 1. Tek Tıkla KDV & Tevkifat Hesaplayıcı penceresini sütun başlıklarını otomatik algılayarak açar.
    pub fn open_vat_tevkifat_dialog(&mut self) {
        self.commit_edit();
        let s_idx = self.wb.active_sheet;
        let sheet = &self.wb.sheets[s_idx];
        let mut src_col: Option<usize> = None;
        let mut buf = String::new();
        for c in 0..sheet.col_count().min(64) {
            buf.clear();
            sheet.format_cell_into(0, c, &self.wb.string_pool, &self.wb.style_table, &mut buf);
            let low = anvilgrid_core::lower_tr_str(buf.trim());
            if low.contains("tutar")
                || low.contains("matrah")
                || low.contains("fiyat")
                || low.contains("bedel")
                || low.contains("amount")
            {
                src_col = Some(c);
                break;
            }
        }
        let s_col = src_col.unwrap_or(self.selection.anchor.col.min(sheet.col_count().saturating_sub(1)));
        let mut last_data_r = 1usize;
        for r in (1..sheet.row_count).rev() {
            if s_col < sheet.col_count() && !sheet.columns[s_col].is_cell_empty(r) {
                last_data_r = r;
                break;
            }
        }
        // Hedef için ilk boş sütunu öner (yoksa s_col + 1)
        let mut tgt_col = s_col + 1;
        while tgt_col < sheet.col_count()
            && !matches!(sheet.columns[tgt_col], anvilgrid_core::ColumnData::Empty { .. })
            && (0..=last_data_r).any(|r| !sheet.columns[tgt_col].is_cell_empty(r))
        {
            tgt_col += 1;
        }
        self.vat_tevkifat_dialog.source_col = s_col;
        self.vat_tevkifat_dialog.target_start_col = tgt_col;
        self.vat_tevkifat_dialog.start_row = 1;
        self.vat_tevkifat_dialog.end_row = last_data_r.max(1);
        self.vat_tevkifat_dialog.error_msg.clear();
        self.vat_tevkifat_dialog.open = true;
    }

    /// KDV Hariç/Dahil (%1, %10, %20 vb.) ve isteğe bağlı Tevkifat (2/10, 5/10, 7/10, 9/10 vb.)
    /// canlı formül sütunlarını, ₺ #,##0.00 para biçimini ve Genel Toplam satırını TEK Undo kaydıyla uygular!
    pub fn apply_vat_tevkifat(&mut self) -> Result<usize, String> {
        let s_idx = self.wb.active_sheet;
        let src_col = self.vat_tevkifat_dialog.source_col;
        let tgt_start = self.vat_tevkifat_dialog.target_start_col;
        let start_r = self.vat_tevkifat_dialog.start_row;
        let end_r = self.vat_tevkifat_dialog.end_row;
        let mode = self.vat_tevkifat_dialog.mode;
        let rate_pct = self.vat_tevkifat_dialog.vat_rate_pct;
        let tev_num = self.vat_tevkifat_dialog.tevkifat_num;
        let add_total = self.vat_tevkifat_dialog.add_grand_total;

        if end_r < start_r {
            return Err("Bitiş satırı başlangıç satırından küçük olamaz.".to_string());
        }
        if end_r - start_r + 1 > 200_000 {
            return Err("Tek seferde en fazla 200.000 satır için KDV/Tevkifat formülü üretilebilir.".to_string());
        }
        if rate_pct > 100 {
            return Err("KDV oranı %0 ile %100 arasında olmalıdır.".to_string());
        }
        if tev_num > 10 {
            return Err("Tevkifat oranı 0/10 ile 10/10 arasında olmalıdır.".to_string());
        }
        let num_out_cols = if tev_num > 0 { 4usize } else { 2usize };
        if src_col >= 16_384 || tgt_start.saturating_add(num_out_cols) > 16_384 {
            return Err("Hedef sütun aralığı maksimum sütun sınırını (16.384 / XFD) aşıyor.".to_string());
        }
        if src_col >= tgt_start && src_col < tgt_start + num_out_cols {
            return Err("Hedef sütun aralığı kaynak tutar sütunuyla çakışamaz.".to_string());
        }
        // Hedef aralıkta birleştirilmiş hücre çakışması varsa kullanıcıyı uyar
        let check_r0 = start_r.saturating_sub(1);
        let check_r1 = if add_total { end_r + 1 } else { end_r };
        let tgt_end_c = tgt_start + num_out_cols - 1;
        if self.wb.sheets[s_idx].merged_ranges.iter().any(|&(mr0, mc0, mr1, mc1)| {
            (mr0 as usize) <= check_r1
                && (mr1 as usize) >= check_r0
                && (mc0 as usize) <= tgt_end_c
                && (mc1 as usize) >= tgt_start
        }) {
            return Err(
                "Hedef KDV/Tevkifat sütunları birleştirilmiş hücrelerle çakışıyor; önce birleştirmeyi çözün veya farklı hedef sütun seçin."
                    .to_string(),
            );
        }

        let max_row_needed = if add_total { end_r + 2 } else { end_r + 1 };
        let max_col_needed = src_col.max(tgt_start + num_out_cols - 1) + 1;
        if self.wb.sheets[s_idx].protected {
            for r in check_r0..=check_r1 {
                for dc in 0..num_out_cols {
                    if self.wb.is_cell_locked(s_idx, r, tgt_start + dc) {
                        return Err(
                            "Sayfa korumalı! Hedef KDV/Tevkifat sütunlarında kilitli hücre var; önce Gözden Geçir → Korumayı Kaldır kullanın."
                                .to_string(),
                        );
                    }
                }
            }
        }

        let has_calculable_row = (start_r..=end_r).any(|r| {
            let has_f = self.wb.sheets[s_idx]
                .formulas
                .contains_key(&(r as u32, src_col as u32));
            has_f
                || !matches!(
                    self.wb.sheets[s_idx].get_cell(r, src_col, &self.wb.string_pool),
                    CellValue::Text(_)
                )
        });
        if !has_calculable_row {
            return Err(
                "Seçili aralıkta hesaplanacak sayısal/boş tutar hücresi bulunmadı (tüm satırlar saf metin)."
                    .to_string(),
            );
        }

        self.wb.sheets[s_idx].ensure_dimensions(max_row_needed, max_col_needed);

        let src_let = col_index_to_letters(src_col);
        let c0 = tgt_start;
        let c1 = tgt_start + 1;
        let c2 = tgt_start + 2;
        let c3 = tgt_start + 3;
        let l0 = col_index_to_letters(c0);
        let l1 = col_index_to_letters(c1);
        let l2 = col_index_to_letters(c2);
        let l3 = col_index_to_letters(c3);

        let fmt_hundredths = |hundredths: u32| -> String {
            let whole = hundredths / 100;
            let frac = hundredths % 100;
            if frac == 0 {
                format!("{whole}")
            } else if frac % 10 == 0 {
                format!("{whole}.{}", frac / 10)
            } else {
                format!("{whole}.{frac:02}")
            }
        };
        let rate_str = fmt_hundredths(rate_pct);
        let div_str = fmt_hundredths(100 + rate_pct);

        let cur_try_style = |wb: &mut Workbook, base_sid: anvilgrid_core::StyleId, bold: bool| {
            let mut st = wb.style_table.get(base_sid).clone();
            st.num_fmt = anvilgrid_core::NumberFormat::CurrencyTry;
            if bold {
                st.bold = true;
            }
            wb.style_table.intern(st)
        };

        let mut changes: Vec<(
            usize,
            usize,
            CellValue,
            CellValue,
            anvilgrid_core::StyleId,
            anvilgrid_core::StyleId,
            Option<String>,
            Option<String>,
        )> = Vec::new();

        // Başlıklar
        let headers: Vec<String> = match (mode, tev_num > 0) {
            (VatCalcMode::ExcludeToInclude, false) => vec![
                format!("KDV (%{})", rate_pct),
                "KDV Dahil".to_string(),
            ],
            (VatCalcMode::IncludeToExclude, false) => vec![
                "KDV Hariç".to_string(),
                format!("KDV (%{})", rate_pct),
            ],
            (VatCalcMode::ExcludeToInclude, true) => vec![
                format!("KDV (%{})", rate_pct),
                format!("Tevkifat ({}/10)", tev_num),
                "Ödenecek KDV".to_string(),
                "Ödenecek Toplam".to_string(),
            ],
            (VatCalcMode::IncludeToExclude, true) => vec![
                "KDV Hariç".to_string(),
                format!("KDV (%{})", rate_pct),
                format!("Tevkifat ({}/10)", tev_num),
                "Ödenecek Toplam".to_string(),
            ],
        };

        if start_r > 0 {
            let hdr_r = start_r - 1;
            for (dc, h_txt) in headers.iter().enumerate() {
                let col = tgt_start + dc;
                self.wb.sheets[s_idx].clear_spill_for_anchor(hdr_r, col, &mut self.wb.string_pool);
                let ov = self.wb.sheets[s_idx].get_cell(hdr_r, col, &self.wb.string_pool);
                let os = self.wb.sheets[s_idx].get_style_id(hdr_r, col);
                let of = self.wb.sheets[s_idx].formulas.remove(&(hdr_r as u32, col as u32));
                let mut hst = self.wb.style_table.get(os).clone();
                hst.bold = true;
                let ns = self.wb.style_table.intern(hst);
                let nv = CellValue::Text(h_txt.clone());
                self.wb.sheets[s_idx].set_cell_raw(hdr_r, col, nv.clone(), &mut self.wb.string_pool);
                self.wb.sheets[s_idx].set_style_id(hdr_r, col, ns);
                changes.push((hdr_r, col, ov, nv, os, ns, of, None));
            }
        }

        let mut rows_done = 0usize;
        for r in start_r..=end_r {
            // Saf metin (formülsüz) ara açıklama/alt-başlık satırlarını atla ki #VALUE! Genel Toplam'ı bozmasın!
            let src_has_formula = self.wb.sheets[s_idx]
                .formulas
                .contains_key(&(r as u32, src_col as u32));
            if !src_has_formula
                && matches!(
                    self.wb.sheets[s_idx].get_cell(r, src_col, &self.wb.string_pool),
                    CellValue::Text(_)
                )
            {
                continue;
            }
            let r1 = r + 1;
            // Kaynak tutar sütununa ₺ biçimi uygula (kilitli değilse)
            if !self.wb.is_cell_locked(s_idx, r, src_col) {
                let os = self.wb.sheets[s_idx].get_style_id(r, src_col);
                let ns = cur_try_style(&mut self.wb, os, false);
                if os != ns {
                    let v = self.wb.sheets[s_idx].get_cell(r, src_col, &self.wb.string_pool);
                    let f = self.wb.sheets[s_idx].formulas.get(&(r as u32, src_col as u32)).cloned();
                    self.wb.sheets[s_idx].set_style_id(r, src_col, ns);
                    changes.push((r, src_col, v.clone(), v, os, ns, f.clone(), f));
                }
            }

            let row_formulas: Vec<(usize, String)> = match (mode, tev_num > 0) {
                (VatCalcMode::ExcludeToInclude, false) => vec![
                    (c0, format!("=ROUND({src_let}{r1}*{rate_str},2)")),
                    (c1, format!("={src_let}{r1}+{l0}{r1}")),
                ],
                (VatCalcMode::IncludeToExclude, false) => vec![
                    (c0, format!("=ROUND({src_let}{r1}/{div_str},2)")),
                    (c1, format!("={src_let}{r1}-{l0}{r1}")),
                ],
                (VatCalcMode::ExcludeToInclude, true) => vec![
                    (c0, format!("=ROUND({src_let}{r1}*{rate_str},2)")),
                    (c1, format!("=ROUND({l0}{r1}*{tev_num}/10,2)")),
                    (c2, format!("={l0}{r1}-{l1}{r1}")),
                    (c3, format!("={src_let}{r1}+{l2}{r1}")),
                ],
                (VatCalcMode::IncludeToExclude, true) => vec![
                    (c0, format!("=ROUND({src_let}{r1}/{div_str},2)")),
                    (c1, format!("={src_let}{r1}-{l0}{r1}")),
                    (c2, format!("=ROUND({l1}{r1}*{tev_num}/10,2)")),
                    (c3, format!("={l0}{r1}+{l1}{r1}-{l2}{r1}")),
                ],
            };

            for (col, f_str) in row_formulas {
                self.wb.sheets[s_idx].clear_spill_for_anchor(r, col, &mut self.wb.string_pool);
                let ov = self.wb.sheets[s_idx].get_cell(r, col, &self.wb.string_pool);
                let os = self.wb.sheets[s_idx].get_style_id(r, col);
                let of = self.wb.sheets[s_idx].formulas.get(&(r as u32, col as u32)).cloned();
                let ns = cur_try_style(&mut self.wb, os, false);
                self.wb.sheets[s_idx]
                    .formulas
                    .insert((r as u32, col as u32), f_str.clone());
                self.wb.sheets[s_idx].set_style_id(r, col, ns);
                changes.push((r, col, ov, CellValue::Empty, os, ns, of, Some(f_str)));
            }
            rows_done += 1;
        }

        if add_total {
            let tot_r = end_r + 1;
            let sr1 = start_r + 1;
            let er1 = end_r + 1;
            let lbl_col = if src_col > 0 { Some(src_col - 1) } else { None };
            if let Some(lc) = lbl_col {
                if (lc < tgt_start || lc >= tgt_start + num_out_cols)
                    && !self.wb.is_cell_locked(s_idx, tot_r, lc)
                {
                    self.wb.sheets[s_idx].clear_spill_for_anchor(tot_r, lc, &mut self.wb.string_pool);
                    let ov = self.wb.sheets[s_idx].get_cell(tot_r, lc, &self.wb.string_pool);
                    let os = self.wb.sheets[s_idx].get_style_id(tot_r, lc);
                    let of = self.wb.sheets[s_idx].formulas.remove(&(tot_r as u32, lc as u32));
                    let mut st = self.wb.style_table.get(os).clone();
                    st.bold = true;
                    let ns = self.wb.style_table.intern(st);
                    let nv = CellValue::Text("Genel Toplam".to_string());
                    self.wb.sheets[s_idx].set_cell_raw(tot_r, lc, nv.clone(), &mut self.wb.string_pool);
                    self.wb.sheets[s_idx].set_style_id(tot_r, lc, ns);
                    changes.push((tot_r, lc, ov, nv, os, ns, of, None));
                }
            }
            let mut sum_cols = Vec::with_capacity(num_out_cols + 1);
            if !self.wb.is_cell_locked(s_idx, tot_r, src_col) {
                sum_cols.push((src_col, src_let.clone()));
            }
            sum_cols.push((c0, l0));
            sum_cols.push((c1, l1));
            if tev_num > 0 {
                sum_cols.push((c2, l2));
                sum_cols.push((c3, l3));
            }
            for (col, col_let) in sum_cols {
                self.wb.sheets[s_idx].clear_spill_for_anchor(tot_r, col, &mut self.wb.string_pool);
                let f_str = format!("=SUM({col_let}{sr1}:{col_let}{er1})");
                let ov = self.wb.sheets[s_idx].get_cell(tot_r, col, &self.wb.string_pool);
                let os = self.wb.sheets[s_idx].get_style_id(tot_r, col);
                let of = self.wb.sheets[s_idx].formulas.get(&(tot_r as u32, col as u32)).cloned();
                let ns = cur_try_style(&mut self.wb, os, true);
                self.wb.sheets[s_idx]
                    .formulas
                    .insert((tot_r as u32, col as u32), f_str.clone());
                self.wb.sheets[s_idx].set_style_id(tot_r, col, ns);
                changes.push((tot_r, col, ov, CellValue::Empty, os, ns, of, Some(f_str)));
            }
        }

        self.wb.sheets[s_idx].finalize_dimensions();
        self.wb.bump_formula_version();
        let _ = anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        if self.wb.sheets[s_idx].filter.has_active_rules() {
            self.wb.recompute_filter(s_idx);
        }
        for ch in &mut changes {
            if ch.7.is_some() {
                ch.3 = self.wb.sheets[s_idx].get_cell(ch.0, ch.1, &self.wb.string_pool);
            }
        }
        if !changes.is_empty() {
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes,
                });
            self.wb.undo_stack.set_last_label("KDV & Tevkifat Hesapla");
            self.wb.dirty = true;
        }
        self.wb.sheets[s_idx].auto_fit_col(src_col, &self.wb.string_pool, &self.wb.style_table);
        for dc in 0..num_out_cols {
            self.wb.sheets[s_idx].auto_fit_col(
                tgt_start + dc,
                &self.wb.string_pool,
                &self.wb.style_table,
            );
        }
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.status_message = if tev_num > 0 {
            format!(
                "KDV (%{}) & Tevkifat ({}/10) uygulandı ({} satır, ₺ #,##0.00)",
                rate_pct, tev_num, rows_done
            )
        } else {
            format!(
                "KDV (%{}) hesaplandı ({} satır, ₺ #,##0.00)",
                rate_pct, rows_done
            )
        };
        Ok(rows_done)
    }

    /// 2. Etkileşimli Formül Hata İzleyici: Belirtilen formül hücresini tek tıkla `=IFERROR(<expr>, <fallback>)`
    /// (`EĞERHATA(..., 0)`) ile sarar (sayfa koruması + tek Ctrl+Z Undo destekli!).
    pub fn wrap_cell_formula_with_iferror(
        &mut self,
        sheet_idx: usize,
        phys_row: usize,
        col: usize,
        fallback: &str,
    ) -> Result<(), String> {
        if sheet_idx >= self.wb.sheets.len() {
            return Err("Geçersiz sayfa indeksi.".to_string());
        }
        if self.wb.is_cell_locked(sheet_idx, phys_row, col) {
            return Err(
                "Bu hücre korumalı! Formülü sarmak için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string(),
            );
        }
        let Some(old_f) = self.wb.sheets[sheet_idx]
            .formulas
            .get(&(phys_row as u32, col as u32))
            .cloned()
        else {
            return Err("Bu hücrede sarılacak bir formül bulunmuyor.".to_string());
        };
        if is_already_iferror_wrapped(&old_f) {
            return Err("Bu formül zaten EĞERHATA / IFERROR ile sarılı.".to_string());
        }
        let old_val = self.wb.sheets[sheet_idx].get_cell(phys_row, col, &self.wb.string_pool);
        if let CellValue::Error(ref ec) = old_val {
            if ec == "#CYCLE!" {
                return Err(
                    "Döngüsel başvuru (#CYCLE!) EĞERHATA ile gizlenemez; formüldeki döngüyü kırın."
                        .to_string(),
                );
            }
            if ec == "#SPILL!" {
                return Err(
                    "Taşma alanı engeli (#SPILL!) EĞERHATA ile giderilemez; taşma bölgesindeki dolu hücreyi temizleyin."
                        .to_string(),
                );
            }
        }
        let canon = anvilgrid_formula::normalize_to_canonical_en(&old_f);
        let body = canon.trim().trim_start_matches('=').trim();
        let fb = if fallback.trim().is_empty() { "0" } else { fallback.trim() };
        let wrapped = anvilgrid_formula::normalize_to_canonical_en(&format!("=IFERROR({},{})", body, fb));
        if anvilgrid_formula::parse_formula(&wrapped).is_err() {
            return Err("Formül EĞERHATA ile sarılamadı (geçersiz sözdizimi).".to_string());
        }
        let sid = self.wb.sheets[sheet_idx].get_style_id(phys_row, col);

        self.wb.sheets[sheet_idx]
            .formulas
            .insert((phys_row as u32, col as u32), wrapped.clone());
        self.wb.bump_formula_version();
        let _ = anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        if self.wb.sheets[sheet_idx].filter.has_active_rules() {
            self.wb.recompute_filter(sheet_idx);
        }
        let new_val = self.wb.sheets[sheet_idx].get_cell(phys_row, col, &self.wb.string_pool);

        self.wb
            .undo_stack
            .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                sheet_idx,
                changes: vec![(
                    phys_row,
                    col,
                    old_val,
                    new_val,
                    sid,
                    sid,
                    Some(old_f),
                    Some(wrapped),
                )],
            });
        self.wb.undo_stack.set_last_label("EĞERHATA ile Sar");
        self.wb.dirty = true;
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        if self.error_audit_dialog.open {
            self.open_error_audit();
        }
        self.status_message = format!(
            "{}!{}{} hücresi EĞERHATA(..., {}) ile sarıldı",
            self.wb.sheets[sheet_idx].name,
            col_index_to_letters(col),
            phys_row + 1,
            fb
        );
        Ok(())
    }

    /// Denetim listesinde tespit edilen tüm kilitsiz kök neden hatalarını tek adımda `IFERROR(..., fallback)` ile sarar.
    pub fn wrap_all_audit_root_errors_with_iferror(&mut self, fallback: &str) -> Result<usize, String> {
        let targets: Vec<(usize, usize, usize)> = self
            .error_audit_dialog
            .root_groups
            .iter()
            .map(|g| (g.root_sheet_idx, g.root_row, g.root_col))
            .collect();
        if targets.is_empty() {
            return Ok(0);
        }
        let fb = if fallback.trim().is_empty() { "0" } else { fallback.trim() };
        let mut by_sheet: std::collections::BTreeMap<
            usize,
            Vec<(
                usize,
                usize,
                CellValue,
                CellValue,
                anvilgrid_core::StyleId,
                anvilgrid_core::StyleId,
                Option<String>,
                Option<String>,
            )>,
        > = std::collections::BTreeMap::new();
        let mut wrapped_count = 0usize;

        for (s_idx, r, c) in targets {
            if s_idx >= self.wb.sheets.len() || self.wb.is_cell_locked(s_idx, r, c) {
                continue;
            }
            let Some(old_f) = self.wb.sheets[s_idx].formulas.get(&(r as u32, c as u32)).cloned()
            else {
                continue;
            };
            if is_already_iferror_wrapped(&old_f) {
                continue;
            }
            let old_val = self.wb.sheets[s_idx].get_cell(r, c, &self.wb.string_pool);
            if matches!(&old_val, CellValue::Error(ec) if ec == "#CYCLE!" || ec == "#SPILL!") {
                continue;
            }
            let canon = anvilgrid_formula::normalize_to_canonical_en(&old_f);
            let body = canon.trim().trim_start_matches('=').trim();
            let wrapped = anvilgrid_formula::normalize_to_canonical_en(&format!("=IFERROR({},{})", body, fb));
            if anvilgrid_formula::parse_formula(&wrapped).is_err() {
                continue;
            }
            let sid = self.wb.sheets[s_idx].get_style_id(r, c);
            self.wb.sheets[s_idx]
                .formulas
                .insert((r as u32, c as u32), wrapped.clone());
            by_sheet.entry(s_idx).or_default().push((
                r,
                c,
                old_val,
                CellValue::Empty,
                sid,
                sid,
                Some(old_f),
                Some(wrapped),
            ));
            wrapped_count += 1;
        }

        if wrapped_count == 0 {
            return Err("Sarılabilir (kilitsiz, döngü/taşma dışı ve henüz EĞERHATA içermeyen) kök formül hatası bulunmadı.".to_string());
        }
        self.wb.bump_formula_version();
        let _ = anvilgrid_formula::FormulaEngine::recalculate_all(&mut self.wb);
        for (s_idx, mut changes) in by_sheet {
            if self.wb.sheets[s_idx].filter.has_active_rules() {
                self.wb.recompute_filter(s_idx);
            }
            for ch in &mut changes {
                ch.3 = self.wb.sheets[s_idx].get_cell(ch.0, ch.1, &self.wb.string_pool);
            }
            self.wb
                .undo_stack
                .push(anvilgrid_core::UndoAction::SetCellsFullBatch {
                    sheet_idx: s_idx,
                    changes,
                });
            self.wb.undo_stack.set_last_label("Toplu EĞERHATA ile Sar");
        }
        self.wb.dirty = true;
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        if self.error_audit_dialog.open {
            self.open_error_audit();
        }
        self.status_message = format!("{} kök hatalı formül EĞERHATA(..., {}) ile sarıldı", wrapped_count, fb);
        Ok(wrapped_count)
    }

    /// 3. Senkronize İki Sayfa Yan Yana Görünümü açar/kapatır.
    pub fn toggle_side_by_side_view(&mut self) -> bool {
        if self.side_by_side_enabled {
            self.commit_edit();
            self.side_by_side_enabled = false;
            self.side_by_side_active_pane = false;
            self.side_by_side_editing_right = false;
            self.status_message = "Yan Yana Görünüm kapatıldı".to_string();
            return false;
        }
        let visible_others: Vec<usize> = (0..self.wb.sheets.len())
            .filter(|&i| i != self.wb.active_sheet && !self.wb.sheets[i].hidden)
            .collect();
        if visible_others.is_empty() {
            self.status_message =
                "Yan Yana Görünüm için en az 2 görünür sayfa gerekir (+ ile yeni sayfa ekleyin)"
                    .to_string();
            return false;
        }
        self.commit_edit();
        self.split_view_enabled = false;
        self.side_by_side_sheet_idx = visible_others[0];
        self.side_by_side_scroll_x = 0.0;
        self.side_by_side_scroll_y = self.scroll_y;
        self.side_by_side_selection = Selection::default();
        self.side_by_side_active_pane = false;
        self.side_by_side_editing_right = false;
        self.side_by_side_enabled = true;
        self.status_message = format!(
            "Yan Yana Görünüm açıldı: {} ↔ {}",
            self.wb.sheets[self.wb.active_sheet].name,
            self.wb.sheets[self.side_by_side_sheet_idx].name
        );
        true
    }

    /// Sayfa gizleme/silme sonrası Yan Yana Görünüm tutarlılığını garanti altına alır:
    /// `< 2` görünür sayfa kalırsa kapatır; sağ bölme gizlendiyse başka görünür sayfaya geçirir.
    pub fn ensure_side_by_side_valid(&mut self) {
        if !self.side_by_side_enabled {
            return;
        }
        if self.wb.visible_sheet_count() < 2 {
            self.side_by_side_enabled = false;
            self.side_by_side_active_pane = false;
            self.side_by_side_editing_right = false;
            self.side_by_side_sheet_idx = 0;
            return;
        }
        if self.side_by_side_sheet_idx >= self.wb.sheets.len()
            || self.wb.sheets[self.side_by_side_sheet_idx].hidden
        {
            self.side_by_side_sheet_idx = (0..self.wb.sheets.len())
                .find(|&i| i != self.wb.active_sheet && !self.wb.sheets[i].hidden)
                .or_else(|| (0..self.wb.sheets.len()).find(|&i| !self.wb.sheets[i].hidden))
                .unwrap_or(0);
            self.side_by_side_selection = Selection::default();
            self.side_by_side_editing_right = false;
        }
    }

    /// Yan Yana Görünümde sağ bölmede görüntülenecek ikinci sayfayı değiştirir.
    pub fn set_side_by_side_sheet(&mut self, sheet_idx: usize) {
        if sheet_idx < self.wb.sheets.len() && !self.wb.sheets[sheet_idx].hidden {
            if self.side_by_side_editing_right {
                self.commit_edit();
            }
            self.side_by_side_sheet_idx = sheet_idx;
            self.side_by_side_scroll_x = 0.0;
            if self.side_by_side_sync_scroll {
                self.side_by_side_scroll_y = self.scroll_y;
            }
            self.side_by_side_selection = Selection::default();
        }
    }

    /// 4. Sütun Özeti verilerinden yeni bir biçimlendirilmiş `"Sütun <X> Özeti"` çalışma sayfası oluşturur!
    pub fn create_column_summary_sheet(&mut self) -> Result<usize, String> {
        let src_sheet_idx = self.wb.active_sheet;
        let col = self.col_summary_dialog.col;
        let col_let = col_index_to_letters(col);
        let src_name = self.wb.sheets[src_sheet_idx].name.clone();
        let sum = self.col_summary_dialog.summary.clone();

        let base_name: String = format!("Sütun {} Özeti", col_let).chars().take(26).collect();
        let mut sheet_name = base_name.clone();
        let mut suf = 2usize;
        while self.wb.sheets.iter().any(|s| {
            anvilgrid_core::lower_tr_str(&s.name) == anvilgrid_core::lower_tr_str(&sheet_name)
        }) {
            sheet_name = format!("{} {}", base_name, suf).chars().take(31).collect();
            suf += 1;
        }

        let total_rows = 16 + sum.top_values.len();
        let mut sh = anvilgrid_core::Sheet::new(sheet_name.clone());
        sh.ensure_dimensions(total_rows.max(20), 4);

        let hdr_sid = self.wb.style_table.intern(CellStyle {
            bold: true,
            bg_color: Some(ColorRgb::new(4, 120, 87)),
            font_color: Some(ColorRgb::new(255, 255, 255)),
            ..Default::default()
        });
        let bold_sid = self.wb.style_table.intern(CellStyle {
            bold: true,
            ..Default::default()
        });
        let dec_sid = self.wb.style_table.intern(CellStyle {
            num_fmt: anvilgrid_core::NumberFormat::Decimal2,
            ..Default::default()
        });
        let pct_sid = self.wb.style_table.intern(CellStyle {
            num_fmt: anvilgrid_core::NumberFormat::Percent,
            ..Default::default()
        });

        sh.set_cell_raw(
            0,
            0,
            CellValue::Text(format!("{} — Sütun {} İstatistik Özeti", src_name, col_let)),
            &mut self.wb.string_pool,
        );
        sh.set_style_id(0, 0, hdr_sid);
        sh.set_style_id(0, 1, hdr_sid);
        sh.set_style_id(0, 2, hdr_sid);
        sh.merged_ranges.push((0, 0, 0, 2));

        let mut r = 2usize;
        let put_metric = |sh: &mut anvilgrid_core::Sheet,
                          pool: &mut anvilgrid_core::StringPool,
                          row: usize,
                          lbl: &str,
                          val: CellValue,
                          val_sid: anvilgrid_core::StyleId| {
            sh.set_cell_raw(row, 0, CellValue::Text(lbl.to_string()), pool);
            sh.set_style_id(row, 0, bold_sid);
            sh.set_cell_raw(row, 1, val, pool);
            if val_sid != 0 {
                sh.set_style_id(row, 1, val_sid);
            }
        };

        put_metric(&mut sh, &mut self.wb.string_pool, r, "Toplam Veri Satırı", CellValue::Int(sum.total_rows as i64), 0);
        r += 1;
        put_metric(&mut sh, &mut self.wb.string_pool, r, "Dolu Hücre", CellValue::Int(sum.non_empty as i64), 0);
        r += 1;
        put_metric(&mut sh, &mut self.wb.string_pool, r, "Boş Hücre", CellValue::Int(sum.blanks as i64), 0);
        r += 1;
        put_metric(&mut sh, &mut self.wb.string_pool, r, "Benzersiz Değer", CellValue::Int(sum.unique_count as i64), 0);
        r += 1;
        if sum.numeric_count > 0 {
            let safe_float = |v: f64| -> CellValue {
                if v.is_finite() {
                    CellValue::Float(v)
                } else {
                    CellValue::Text("Taşma".to_string())
                }
            };
            put_metric(&mut sh, &mut self.wb.string_pool, r, "Sayısal Hücre", CellValue::Int(sum.numeric_count as i64), 0);
            r += 1;
            put_metric(&mut sh, &mut self.wb.string_pool, r, "Toplam", safe_float(sum.sum), dec_sid);
            r += 1;
            put_metric(&mut sh, &mut self.wb.string_pool, r, "Ortalama", safe_float(sum.avg), dec_sid);
            r += 1;
            put_metric(&mut sh, &mut self.wb.string_pool, r, "Medyan", safe_float(sum.median), dec_sid);
            r += 1;
            put_metric(&mut sh, &mut self.wb.string_pool, r, "Standart Sapma", safe_float(sum.std_dev), dec_sid);
            r += 1;
            put_metric(&mut sh, &mut self.wb.string_pool, r, "En Küçük (Min)", safe_float(sum.min), dec_sid);
            r += 1;
            put_metric(&mut sh, &mut self.wb.string_pool, r, "En Büyük (Maks)", safe_float(sum.max), dec_sid);
            r += 1;
        }

        if !sum.top_values.is_empty() {
            r += 1;
            for (c, h) in ["En Sık Değer", "Adet", "Pay (%)"].iter().enumerate() {
                sh.set_cell_raw(r, c, CellValue::Text((*h).to_string()), &mut self.wb.string_pool);
                sh.set_style_id(r, c, hdr_sid);
            }
            r += 1;
            let denom = sum.non_empty.max(1) as f64;
            for (val, cnt) in &sum.top_values {
                sh.set_cell_raw(r, 0, CellValue::Text(val.clone()), &mut self.wb.string_pool);
                sh.set_cell_raw(r, 1, CellValue::Int(*cnt as i64), &mut self.wb.string_pool);
                sh.set_cell_raw(r, 2, CellValue::Float(*cnt as f64 / denom), &mut self.wb.string_pool);
                sh.set_style_id(r, 2, pct_sid);
                r += 1;
            }
        }

        sh.finalize_dimensions();
        for c in 0..3 {
            sh.auto_fit_col(c, &self.wb.string_pool, &self.wb.style_table);
        }
        let new_idx = self.wb.sheets.len();
        self.wb.sheets.push(sh);
        self.wb.active_sheet = new_idx;
        self.wb.dirty = true;
        self.selection.set_single(0, 0);
        self.sync_formula_bar_from_selection();
        self.stats_dirty = true;
        self.status_message = format!("'{}' özet sayfası oluşturuldu", sheet_name);
        Ok(new_idx)
    }

    /// 5. Aktif hücrenin tam stilini (`NumberFormat`, dolgu, yazı tipi, kenarlık) `settings.json`'a
    /// kalıcı "Kayıtlı Hücre Stili" olarak kaydeder.
    pub fn save_active_cell_as_style_preset(&mut self, raw_name: &str) -> Result<usize, String> {
        let name = raw_name.trim();
        if name.is_empty() {
            return Err("Stil adı boş olamaz.".to_string());
        }
        let clean_name: String = name.chars().take(32).collect();
        let style = self.active_cell_style();
        let low = anvilgrid_core::lower_tr_str(&clean_name);
        if let Some(pos) = self
            .settings
            .saved_cell_styles
            .iter()
            .position(|p| anvilgrid_core::lower_tr_str(&p.name) == low)
        {
            self.settings.saved_cell_styles[pos].name = clean_name.clone();
            self.settings.saved_cell_styles[pos].style = style;
            if !cfg!(test) {
                crate::persistence::save_settings(&self.settings);
            }
            self.status_message = format!("Kayıtlı stil güncellendi: {}", clean_name);
            return Ok(pos);
        }
        let mut evicted_name: Option<String> = None;
        while self.settings.saved_cell_styles.len() >= crate::persistence::MAX_SAVED_CELL_STYLES {
            let old = self.settings.saved_cell_styles.remove(0);
            evicted_name = Some(old.name);
        }
        self.settings
            .saved_cell_styles
            .push(crate::persistence::SavedCellStylePreset {
                name: clean_name.clone(),
                style,
            });
        let idx = self.settings.saved_cell_styles.len() - 1;
        if !cfg!(test) {
            crate::persistence::save_settings(&self.settings);
        }
        self.status_message = if let Some(ev) = evicted_name {
            format!(
                "Özel hücre stili kaydedildi: {} (24 sınırında en eski '{}' çıkarıldı)",
                clean_name, ev
            )
        } else {
            format!("Özel hücre stili kaydedildi: {}", clean_name)
        };
        Ok(idx)
    }

    /// `settings.json`'da kayıtlı bir kullanıcı stilini seçili aralığa tek tıkla uygular (Undo + koruma destekli).
    pub fn apply_saved_cell_style(&mut self, idx: usize) -> bool {
        let Some(preset) = self.settings.saved_cell_styles.get(idx).cloned() else {
            return false;
        };
        let s_idx = self.wb.active_sheet;
        let (r0, r1, c0, c1) = self.selection.normalized();
        if self.wb.sheets[s_idx].protected {
            let vis_total = self.wb.sheets[s_idx]
                .filter
                .visible_row_count(self.wb.sheets[s_idx].row_count);
            let end_r = r1.min(vis_total.saturating_sub(1)).min(r0 + 100_000);
            for vr in r0..=end_r {
                if let Some(pr) = self.wb.sheets[s_idx].filter.physical_row(vr) {
                    for c in c0..=c1 {
                        if self.wb.is_cell_locked(s_idx, pr, c) {
                            self.status_message =
                                "Seçimde korumalı hücre var! Stil uygulamak için Gözden Geçir → Korumayı Kaldır kullanın."
                                    .to_string();
                            return false;
                        }
                    }
                }
            }
        }
        let target_style = preset.style;
        self.apply_style_to_selection(|st| {
            // Görsel stil uygulanırken hedef hücrenin mevcut koruma bayraklarını (`locked`, `hidden_formula`) koru!
            let prev_locked = st.locked;
            let prev_hidden = st.hidden_formula;
            *st = target_style.clone();
            st.locked = prev_locked;
            st.hidden_formula = prev_hidden;
        });
        self.wb
            .undo_stack
            .set_last_label(format!("Kayıtlı Stil: {}", preset.name));
        self.status_message = format!("Kayıtlı stil uygulandı: {}", preset.name);
        true
    }

    /// `settings.json`'dan kayıtlı bir özel hücre stilini siler.
    pub fn delete_saved_cell_style(&mut self, idx: usize) -> bool {
        if idx >= self.settings.saved_cell_styles.len() {
            return false;
        }
        let removed = self.settings.saved_cell_styles.remove(idx);
        if !cfg!(test) {
            crate::persistence::save_settings(&self.settings);
        }
        self.status_message = format!("Kayıtlı stil silindi: {}", removed.name);
        true
    }
}

/// Bir formülün hâlihazırda `IFERROR(` veya Türkçe `EĞERHATA(` (`eğerhata(` dahil) ile
/// sarılı olup olmadığını Türkçe harf duyarlı olarak denetler.
pub fn is_already_iferror_wrapped(formula: &str) -> bool {
    let body = formula.trim().trim_start_matches('=').trim();
    let open_pos = if body.to_ascii_uppercase().starts_with("IFERROR(") {
        Some("IFERROR".len())
    } else if anvilgrid_core::lower_tr_str(body).starts_with("eğerhata(") {
        body.find('(')
    } else {
        None
    };
    let Some(open_pos) = open_pos else {
        return false;
    };
    let mut depth = 0usize;
    let mut in_str = false;
    let mut chars = body[open_pos..].char_indices().peekable();
    while let Some((rel_i, ch)) = chars.next() {
        if in_str {
            if ch == '"' {
                if chars.peek().is_some_and(|&(_, next_ch)| next_ch == '"') {
                    chars.next();
                } else {
                    in_str = false;
                }
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return open_pos + rel_i + ch.len_utf8() == body.len();
                }
            }
            _ => {}
        }
    }
    false
}

/// Metin olarak saklanmış Türkçe/uluslararası sayı dizesini (`"1.250,50"`, `"₺ 500,00"`, `"%12,5"`,
/// `"'420"`, `"-340,25"`, `"(1.200,00)"`) sayıya dönüştürür; saf metin veya tarihlerde `None` döner.
pub fn parse_text_stored_number(raw: &str) -> Option<f64> {
    let mut s = raw.trim().replace('\u{00A0}', " ");
    if let Some(stripped) = s.strip_prefix('\'') {
        s = stripped.trim().to_string();
    }
    if s.is_empty() {
        return None;
    }
    let mut is_percent = false;
    if s.starts_with('%') {
        is_percent = true;
        s = s.trim_start_matches('%').trim().to_string();
    } else if s.ends_with('%') {
        is_percent = true;
        s = s.trim_end_matches('%').trim().to_string();
    }

    // Para birimi önek/soneklerini temizle
    for sym in ["₺", "TL", "tl", "TRY", "USD", "EUR", "$", "€", "£"] {
        if let Some(rest) = s.strip_prefix(sym) {
            s = rest.trim().to_string();
        }
        if let Some(rest) = s.strip_suffix(sym) {
            s = rest.trim().to_string();
        }
    }

    let mut negative = false;
    if s.starts_with('(') && s.ends_with(')') && s.len() >= 3 {
        negative = true;
        s = s[1..s.len() - 1].trim().to_string();
    }
    if let Some(rest) = s.strip_prefix('-') {
        negative = !negative;
        s = rest.trim().to_string();
    } else if let Some(rest) = s.strip_prefix('+') {
        s = rest.trim().to_string();
    }
    // Para birimi işaretten veya parantez açılışından sonra da olabilir (ör. "-₺ 500,00", "(1.200,00 ₺)")
    for sym in ["₺", "TL", "tl", "TRY", "USD", "EUR", "$", "€", "£"] {
        if let Some(rest) = s.strip_prefix(sym) {
            s = rest.trim().to_string();
        }
        if let Some(rest) = s.strip_suffix(sym) {
            s = rest.trim().to_string();
        }
    }

    // Ara boşlukları (binlik boşluk) temizle, ancak harf/tarih karakteri varsa reddet!
    let compact: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return None;
    }
    if !compact.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') {
        return None;
    }
    if !compact.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    // Başında sıfır olan kimlik/kodları (telefon "0532...", posta kodu "06100", stok kodu "00123") bozma!
    if compact.len() > 1
        && compact.starts_with('0')
        && !compact.starts_with("0.")
        && !compact.starts_with("0,")
    {
        return None;
    }

    let dot_count = compact.matches('.').count();
    let comma_count = compact.matches(',').count();

    // Tarih deseni reddi: ör. "12.05.2026" (iki nokta ve ortadaki parça 2 basamaklı)
    if dot_count >= 2 && comma_count == 0 {
        let parts: Vec<&str> = compact.split('.').collect();
        if !parts.iter().skip(1).all(|p| p.len() == 3) {
            return None;
        }
    }
    if comma_count >= 2 && dot_count == 0 {
        let parts: Vec<&str> = compact.split(',').collect();
        if !parts.iter().skip(1).all(|p| p.len() == 3) {
            return None;
        }
    }

    let normalized = match (dot_count, comma_count) {
        (0, 0) => compact,
        (0, 1) => {
            // Tek virgül: Türkçe ondalık ayırıcı (ör. "340,25", "12,5")
            compact.replace(',', ".")
        }
        (1, 0) => {
            // Tek nokta: 3 basamak sonrası ise ve başlangıç <= 3 basamaksa Türkçe binlik ("1.250"), aksi halde ondalık ("12.5")
            let (left, right) = compact.split_once('.')?;
            if right.len() == 3 && !left.is_empty() && left.len() <= 3 && !left.starts_with('0') {
                format!("{}{}", left, right)
            } else {
                compact
            }
        }
        (_, 1) if compact.rfind(',') > compact.rfind('.') => {
            // Türkçe format: "1.250,50" -> "1250.50"
            compact.replace('.', "").replace(',', ".")
        }
        (1, _) if compact.rfind('.') > compact.rfind(',') => {
            // ABD/EN format: "1,250.50" -> "1250.50"
            compact.replace(',', "")
        }
        (_, 0) => {
            // Birden fazla nokta (binlik): "1.250.000"
            compact.replace('.', "")
        }
        (0, _) => {
            // Birden fazla virgül (binlik): "1,250,000"
            compact.replace(',', "")
        }
        _ => return None,
    };

    let mut val = normalized.parse::<f64>().ok()?;
    if !val.is_finite() {
        return None;
    }
    if negative {
        val = -val;
    }
    if is_percent {
        val /= 100.0;
    }
    Some(val)
}

fn float_to_clean_cell(v: f64) -> CellValue {
    if v.fract().abs() < 1e-12 && v.abs() < 1e15 {
        CellValue::Int(v.round() as i64)
    } else {
        CellValue::Float(v)
    }
}

fn parse_scenario_cell_value(raw: &str) -> CellValue {
    let t = raw.trim();
    if t.is_empty() {
        return CellValue::Empty;
    }
    if let Ok(i) = t.parse::<i64>() {
        return CellValue::Int(i);
    }
    if let Ok(f) = t.parse::<f64>().or_else(|_| t.replace(',', ".").parse::<f64>()) {
        if f.is_finite() {
            return float_to_clean_cell(f);
        }
    }
    if t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("doğru") {
        return CellValue::Bool(true);
    }
    if t.eq_ignore_ascii_case("false") || t.eq_ignore_ascii_case("yanlış") {
        return CellValue::Bool(false);
    }
    CellValue::Text(t.to_string())
}

fn parse_numeric_list(raw: &str) -> Result<Vec<f64>, String> {
    let mut out = Vec::new();
    for tok in raw.split(|c| c == ',' || c == ';' || c == '\n') {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        let v = t
            .parse::<f64>()
            .map_err(|_| format!("Geçersiz sayısal değer: '{}'", t))?;
        if !v.is_finite() {
            return Err(format!("Sonlu olmayan sayı: '{}'", t));
        }
        out.push(v);
    }
    Ok(out)
}

/// Cross-Suite AnvilGrid → AnvilWrite köprü dosyasının yolu (`%LOCALAPPDATA%\AnvilForge\bridge_last_table.json`).
pub fn bridge_snapshot_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|base| base.join("AnvilForge").join("bridge_last_table.json"))
}

/// Canlı tablo köprüsü JSON anlık görüntüsünü belirtilen yola güvenli biçimde yazar.
pub fn write_bridge_table_snapshot_to(
    path: &std::path::Path,
    snapshot: &BridgeTableSnapshot,
) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(snapshot)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    std::fs::write(path, json)
}

/// Kurulu `AnvilPress.exe` çalıştırılabilir dosyasını arar.
pub fn resolve_anvilpress_exe() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            candidates.push(dir.join("AnvilPress.exe"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("AnvilPress").join("AnvilPress.exe"));
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let lp = PathBuf::from(local);
        candidates.push(lp.join("Programs").join("AnvilPress").join("AnvilPress.exe"));
        candidates.push(lp.join("AnvilPress").join("AnvilPress.exe"));
    }
    candidates.push(PathBuf::from(r"C:\Program Files\AnvilPress\AnvilPress.exe"));
    candidates.into_iter().find(|p| p.is_file())
}

/// Dışa aktarılan PDF dosyasını AnvilPress ile (bulunamazsa varsayılan PDF görüntüleyici ile) açar.
pub fn open_in_anvilpress(pdf_path: &std::path::Path) -> Result<String, String> {
    if !pdf_path.exists() {
        return Err("PDF dosyası bulunamadı".to_string());
    }
    if cfg!(test) {
        return Ok(format!(
            "AnvilPress'te açılmaya hazır: {}",
            pdf_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("rapor.pdf")
        ));
    }
    if let Some(exe) = resolve_anvilpress_exe() {
        std::process::Command::new(&exe)
            .arg(pdf_path)
            .spawn()
            .map_err(|e| format!("AnvilPress başlatılamadı: {}", e))?;
        return Ok("PDF dosyası AnvilPress'te açıldı".to_string());
    }
    crate::win_icon::open_shell_target(&pdf_path.to_string_lossy())
        .map_err(|e| format!("PDF açılamadı: {}", e))?;
    Ok("PDF dosyası varsayılan görüntüleyicide açıldı".to_string())
}

fn current_utc_iso_timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("unix:{}", secs)
}

fn format_human_utc_timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    // Howard Hinnant civil-from-days algorithm (pure Rust, 0 extra crates)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{:02}.{:02}.{:04} {:02}:{:02} UTC", d, m, year, hh, mm)
}

/// G08: Veri doğrulama sınır değerini Türkçe binlik ayırıcıyla okunaklı biçimlendirir (ör. `100000` → `100.000`).
pub fn format_tr_validation_bound(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        let neg = v < 0.0;
        let abs_i = v.abs().round() as u64;
        let s = abs_i.to_string();
        let bytes = s.as_bytes();
        let mut out = String::with_capacity(s.len() + s.len() / 3 + 1);
        if neg {
            out.push('-');
        }
        for (i, &b) in bytes.iter().enumerate() {
            if i > 0 && (bytes.len() - i) % 3 == 0 {
                out.push('.');
            }
            out.push(b as char);
        }
        out
    } else {
        let mut buf = String::new();
        anvilgrid_core::format_general_float(v, &mut buf);
        buf.replace('.', ",")
    }
}

/// G14: `CellValue` değerini `DataValidation::validate` için metne çevirir.
pub fn cell_value_to_validation_str(cv: &CellValue) -> String {
    match cv {
        CellValue::Empty => String::new(),
        CellValue::Int(i) => i.to_string(),
        CellValue::Float(f) | CellValue::Date(f) => {
            let mut s = String::new();
            anvilgrid_core::format_general_float(*f, &mut s);
            s
        }
        CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        CellValue::Text(s) => s.clone(),
        CellValue::Error(e) => e.clone(),
    }
}

/// G23: Tanımlı ad girişini doğrular, Türkçe ondalık virgül sabitlerini (`0,20` → `0.20`)
/// kanonik biçime çevirir ve geçersiz girdiyi mevcut tanımı bozmadan reddeder.
pub fn validate_and_normalize_defined_name(
    raw_name: &str,
    raw_ref: &str,
) -> Result<(String, String), String> {
    let nm = raw_name.trim();
    if nm.is_empty() {
        return Err("Tanımlı ad boş olamaz.".to_string());
    }
    let first = nm.chars().next().unwrap();
    if !(first.is_alphabetic() || first == '_') {
        return Err("Tanımlı ad bir harf veya '_' ile başlamalıdır.".to_string());
    }
    if !nm
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    {
        return Err("Tanımlı ad yalnızca harf, rakam, '_' ve '.' içerebilir.".to_string());
    }
    if anvilgrid_core::parse_a1_ref(nm).is_some() {
        return Err(format!("'{}' geçerli bir hücre adresiyle çakışıyor.", nm));
    }

    let rf_trimmed = raw_ref.trim().trim_start_matches('=').trim();
    if rf_trimmed.is_empty() {
        return Err("Başvuru veya sabit değeri boş olamaz.".to_string());
    }

    // Türkçe ondalık virgül sabiti (ör. `0,20`, `-12,5`) → kanonik nokta (`0.20`, `-12.5`)
    let normalized = if rf_trimmed.contains(',')
        && !rf_trimmed.contains('.')
        && !rf_trimmed.contains('(')
        && !rf_trimmed.contains(';')
        && !rf_trimmed.contains('!')
        && rf_trimmed.replace(',', ".").parse::<f64>().is_ok()
    {
        rf_trimmed.replace(',', ".")
    } else {
        let with_eq = format!("={}", rf_trimmed);
        let canon = anvilgrid_formula::normalize_to_canonical_en(&with_eq);
        canon.strip_prefix('=').unwrap_or(&canon).to_string()
    };

    // İfadeyi kaydetmeden önce sözdizimsel olarak doğrula!
    if let Err(e) = anvilgrid_formula::parse_formula(&format!("={}", normalized)) {
        return Err(format!("Geçersiz başvuru/formül: {}", e));
    }
    Ok((nm.to_uppercase(), normalized))
}

/// RFC 4180 / elektronik tablo uyumlu çok satırlı TSV ayrıştırıcısı (`"Satır 1\nSatır 2"` destekli).
pub fn parse_tsv_cells(text: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut cur_row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut in_quotes = false;
    let mut at_field_start = true;

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else if ch == '\r' {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                field.push('\n');
            } else {
                field.push(ch);
            }
        } else if ch == '"' && at_field_start {
            in_quotes = true;
            at_field_start = false;
        } else if ch == '\t' {
            cur_row.push(std::mem::take(&mut field));
            at_field_start = true;
        } else if ch == '\r' || ch == '\n' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            cur_row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut cur_row));
            at_field_start = true;
        } else {
            field.push(ch);
            at_field_start = false;
        }
    }
    if !field.is_empty() || !cur_row.is_empty() {
        cur_row.push(field);
        rows.push(cur_row);
    }
    rows
}
