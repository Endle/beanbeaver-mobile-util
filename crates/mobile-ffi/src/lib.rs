//! The UniFFI seam over [`spend_core`], [`price_history`] and
//! [`store_locations`], and the single library both phone apps link.
//!
//! # This library carries two namespaces
//!
//! It depends on `bb-receipt-ffi` purely so that crate's scaffolding lands in
//! the same artifact. The result is one `libbb_mobile_ffi.{so,a,dylib}` exposing
//! **both** `bb_mobile_ffi` (this crate) and `bb_receipt_ffi` (the parse core),
//! so each app pins only this repo and runs one codegen step:
//!
//! ```text
//! uniffi-bindgen generate --library libbb_mobile_ffi.so --language kotlin
//!   -> uniffi/bb_mobile_ffi/…   and   uniffi/bb_receipt_ffi/…
//! ```
//!
//! Two things about that arrangement are load-bearing and easy to undo by
//! accident. Both were established by measurement, not by reading docs:
//!
//! 1. **The `use bb_receipt_ffi as _;` below is not decoration.** A dependency
//!    that is never referenced does not get linked into a `cdylib`, and uniffi's
//!    scaffolding is `#[no_mangle]` statics with nothing referencing them. Drop
//!    that line and the library builds, shrinks from ~59 MB to ~700 KB, and
//!    bindgen silently emits **one** namespace — no error anywhere. CI asserts
//!    both namespaces are present for exactly this reason.
//!
//! 2. **Every type here is prefixed `Spend`.** In Swift both namespaces are
//!    generated into one module, so a type name shared with `bb-receipt-ffi`
//!    is a redeclaration error. Core already exports `ItemTag`, `ReceiptItem`,
//!    `Phase`, `ScanTimings` and ~20 more; it exports nothing starting `Spend`.
//!    Adding an unprefixed type here breaks the iOS build and only the iOS
//!    build.
//!
//! No `uniffi.toml` and no `cdylib_name` are needed: in `--library` mode uniffi
//! stamps the scanned artifact's name into every namespace it emits.
//!
//! # Why the types are mirrored rather than reused
//!
//! [`spend_core`] has no dependencies at all — that is what lets it be tested
//! anywhere, and it is worth keeping. So the records below mirror its types and
//! convert at the boundary. The duplication is mechanical and the compiler
//! checks it; the alternative is a `uniffi` feature reaching down into a crate
//! whose whole value is not having one.

// Load-bearing. See item 1 in the module docs — without this the parse core's
// namespace silently vanishes from the built library.
use bb_receipt_ffi as _;

use price_history as history;
use spend_core as core;
use store_locations as stores;

uniffi::setup_scaffolding!();

// ---------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------

/// A calendar date, already resolved in the caller's local timezone.
///
/// The app resolves this, not Rust: turning an instant into a local date needs a
/// timezone database *and* the offset in force at that instant, which each OS
/// already has (`Instant.atZone(systemDefault())` / `Calendar.current`).
#[derive(uniffi::Record)]
pub struct SpendDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

/// One classification tag. Mirrors core's `ItemTag`, renamed to keep the two
/// namespaces from colliding in Swift's single module.
#[derive(uniffi::Record)]
pub struct SpendTag {
    pub path: String,
    pub display: String,
}

/// One line item, projected down to what the arithmetic reads.
#[derive(uniffi::Record)]
pub struct SpendItem {
    pub description: String,
    pub price: String,
    pub tags: Vec<SpendTag>,
}

/// One scanned receipt, projected down to what the arithmetic reads.
///
/// Deliberately **not** the app's whole spend record: that carries a full parse
/// result including `rawText` and `beancount`, and both apps recompute the
/// summary on every render, so passing the full thing would copy every OCR dump
/// per frame. Mapping a record into this is about ten lines per platform.
#[derive(uniffi::Record)]
pub struct SpendInput {
    pub id: String,
    pub date_iso: Option<String>,
    /// Carried explicitly so "a placeholder date doesn't count" stays one rule
    /// in one place, rather than two per-platform mappings that can drift.
    pub date_is_placeholder: bool,
    pub scanned_on: SpendDate,
    pub is_excluded: bool,
    pub total: String,
    pub tax: Option<String>,
    pub items: Vec<SpendItem>,
}

/// What a category is selected by — a whole top-level group, or one leaf in it.
///
/// A root is selected by its raw tag id, not its display label: matching on the
/// label would drop every item in the group that didn't carry the root tag.
#[derive(uniffi::Enum)]
pub enum SpendCategory {
    Root { id: String },
    Leaf { label: String },
}

// ---------------------------------------------------------------------------
// Outputs
// ---------------------------------------------------------------------------

/// One leaf category — the most specific label the classifier reached.
#[derive(uniffi::Record)]
pub struct SpendLeaf {
    pub label: String,
    pub amount: f64,
    pub item_count: u32,
}

/// One top-level category and the leaves beneath it, largest first.
#[derive(uniffi::Record)]
pub struct SpendRootGroup {
    pub id: String,
    pub label: String,
    pub amount: f64,
    pub item_count: u32,
    pub leaves: Vec<SpendLeaf>,
}

/// A month's arithmetic. Every figure comes from the items, not the receipt
/// total; `receipt_total` is carried solely to reconcile against.
#[derive(uniffi::Record)]
pub struct SpendMonth {
    pub id: String,
    /// English. The caller has `year`/`month` if it would rather localize.
    pub label: String,
    pub year: i32,
    pub month: u32,
    pub tracked: f64,
    pub items_total: f64,
    pub roots: Vec<SpendRootGroup>,
    pub tax: f64,
    pub receipt_total: f64,
    pub receipt_count: u32,
    pub excluded_count: u32,
    pub unreadable_price_count: u32,
    /// Includes excluded records — the Receipts list still shows those.
    pub record_ids: Vec<String>,
    pub max_leaf_amount: f64,
    pub unaccounted: Option<f64>,
}

/// One line item, identified well enough for the caller to find its own object.
#[derive(uniffi::Record)]
pub struct SpendItemEntry {
    pub id: String,
    pub record_id: String,
    pub item_index: u32,
    pub description: String,
    pub price: String,
    pub amount: f64,
}

/// One receipt's contribution to a category.
#[derive(uniffi::Record)]
pub struct SpendReceiptGroup {
    pub record_id: String,
    pub entries: Vec<SpendItemEntry>,
    pub amount: f64,
    /// Context only — never what the group spends.
    pub receipt_total: Option<f64>,
}

/// Which day of the week a week starts on.
///
/// **A name, not a number, on purpose.** This crossed the seam as
/// `1 = Sunday … 7 = Saturday` (ICU's numbering, what
/// `Calendar.current.firstWeekday` returns) until a doc comment was the only
/// thing standing between that and Kotlin's `DayOfWeek`, which numbers
/// `MONDAY = 1`. Both conventions compile and passing the wrong one is silent:
/// nothing errors, the chart still draws, the two apps just bucket the same
/// receipts into different weeks.
///
/// Each app converts from its own named type at its own edge. UniFFI generates
/// a Swift and a Kotlin enum, so neither conversion can be off by one without
/// naming a day it did not mean.
#[derive(uniffi::Enum)]
pub enum SpendWeekday {
    Sunday,
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
}

/// A half-open span of days, `[start, end)` — a receipt dated `end` belongs to
/// the next span.
#[derive(uniffi::Record)]
pub struct SpendDateRange {
    pub start: SpendDate,
    pub end: SpendDate,
}

/// One bucket of a trend series, carrying the span it covers.
///
/// The span travels with the amount because the newest bucket is normally a
/// *partial* week — the one containing today — and only the view can say so.
#[derive(uniffi::Record)]
pub struct SpendTrendPoint {
    pub range: SpendDateRange,
    pub amount: f64,
}

/// The weekly series behind the home chart and the scoped week-over-week card.
///
/// Every figure is rounded to whole cents, so the value that crosses this seam
/// is the value drawn: two identical weeks give a `delta` of exactly `0.0`, and
/// a view can say "same as last week" with a plain comparison.
#[derive(uniffi::Record)]
pub struct SpendTrend {
    /// Oldest first. The last is the week containing today, and is partial for
    /// six days out of seven.
    pub points: Vec<SpendTrendPoint>,
    /// The mean of `points` — the chart's dashed reference line.
    pub mean: f64,
    /// `week_to_date` minus `previous_week_to_date` — "↑ $15.20 vs last week".
    ///
    /// **Not the newest bucket minus the one before it.** The newest bucket is a
    /// partial week six days out of seven, so that comparison reads as a steep
    /// decline every Monday. This compares the week so far against the same span
    /// of the previous week.
    pub delta: f64,
    /// This week from its first day through today inclusive.
    pub week_to_date: f64,
    /// The same span shifted back seven days.
    pub previous_week_to_date: f64,
    /// The span `week_to_date` covers; `previous_week_to_date` covers it shifted
    /// back seven days.
    pub week_to_date_range: SpendDateRange,
    /// The trailing window ending today inclusive — the "last 30 days" figure.
    pub rolling: f64,
    pub rolling_range: SpendDateRange,
}

/// A month's two clock-relative figures, and the windows they cover — what the
/// home slip prints under the total.
///
/// Separate from [`SpendMonth`] on purpose: `spend_month` is pure over records
/// and takes no date, and folding a today-dependent field into it would take
/// that property away from every caller that doesn't want it. The cost is one
/// more crossing per render on the home screen, which is the screen already
/// making two.
#[derive(uniffi::Record)]
pub struct SpendMonthFacts {
    /// What the total covers: the 1st through today inclusive while the month
    /// is in progress, the whole month once it is over.
    pub window: SpendDateRange,
    /// Days in `window` — the divisor behind `daily_average`.
    pub days: u32,
    /// The month's tracked total over `days`.
    ///
    /// The numerator is the whole tracked total, not the sum over `window`, so
    /// `daily_average × days` reconciles with the figure printed above it.
    pub daily_average: f64,
    /// `window` shifted back a month, clamped to that month's own length — a
    /// 31-day window asks February for its 28 rather than spilling into March.
    pub previous_window: SpendDateRange,
    /// What `previous_window` came to. **Actual, never a projection.**
    pub previous_total: f64,
}

// ---------------------------------------------------------------------------
// Price history — inputs
//
// A projection of its own rather than more fields on `SpendInput`: the spend
// screens cross this seam on every render, and every one of them would pay for
// fields only the Items screen reads. An added record field is also a break at
// every Swift constructor; a new record breaks nothing.
// ---------------------------------------------------------------------------

/// One receipt, projected for [`spend_price_history`].
#[derive(uniffi::Record)]
pub struct SpendHistoryReceipt {
    pub id: String,
    /// `result.merchant`.
    pub merchant: String,
    /// `result.merchantMatch.canonical`.
    pub merchant_family: Option<String>,
    pub date_iso: Option<String>,
    pub date_is_placeholder: bool,
    /// The receipt's branch, from [`spend_store_directory`]: `None` when the
    /// receipt is unlocated.
    pub location: Option<SpendStoreRef>,
    pub items: Vec<SpendHistoryItem>,
}

/// A branch as [`spend_store_directory`] names it: a location's `id` and
/// `label`.
#[derive(uniffi::Record, Clone)]
pub struct SpendStoreRef {
    pub id: String,
    pub label: String,
}

/// One printed line, projected for [`spend_price_history`].
#[derive(uniffi::Record)]
pub struct SpendHistoryItem {
    pub description: String,
    /// `item.itemNumber`.
    pub item_number: Option<String>,
    pub price: String,
    pub quantity: i32,
    pub tags: Vec<SpendTag>,
    /// `item.giftCard != nil`.
    pub is_gift_card: bool,
}

/// What an item key's `value` is.
#[derive(uniffi::Enum)]
pub enum SpendItemKeyKind {
    /// A printed product code.
    Code,
    /// A cleaned, uppercased description.
    Name,
}

/// One item at one merchant. Three strings, so an app can persist it as it is
/// and hand it back inside a [`SpendProductLink`].
#[derive(uniffi::Record)]
pub struct SpendItemKey {
    pub merchant: String,
    pub kind: SpendItemKeyKind,
    pub value: String,
}

/// The user's decision that items are one product. The app stores these;
/// passing a different list is how a merge, a split or a rename happens.
#[derive(uniffi::Record)]
pub struct SpendProductLink {
    pub id: String,
    pub name: String,
    pub members: Vec<SpendItemKey>,
}

// ---------------------------------------------------------------------------
// Price history — outputs
//
// Money crosses as dollars in an `f64`, like every other figure here, so the
// apps format it with the formatter they already use. It is exact cents on the
// Rust side; dividing by 100 is the only step.
// ---------------------------------------------------------------------------

/// What a history is keyed by.
#[derive(uniffi::Enum)]
pub enum SpendHistoryKey {
    Item {
        key: SpendItemKey,
    },
    /// A [`SpendProductLink::id`].
    Product {
        id: String,
    },
}

/// Where a purchase's unit count came from.
#[derive(uniffi::Enum)]
pub enum SpendUnitsBasis {
    /// Nothing said otherwise.
    Assumed,
    /// The parser recorded a quantity above one.
    Recorded,
    /// The amount is an exact multiple of another price paid for it here —
    /// a reading, so show it as one ("2 × $6.49").
    Inferred,
}

/// Whether one merchant's prices for an item are a price at all.
#[derive(uniffi::Enum)]
pub enum SpendPricing {
    /// At most one readable price.
    Single,
    /// Prices repeat; a change between purchases is a real price change.
    Steady,
    /// Prices don't repeat (weighed, or a department line). Show what was paid;
    /// draw no trend and claim no change.
    Varies,
}

/// One printed line that bought something.
#[derive(uniffi::Record)]
pub struct SpendPurchase {
    pub receipt_id: String,
    pub item_index: u32,
    pub merchant: String,
    /// As printed, deal text and all.
    pub description: String,
    /// `None` when the receipt's date is missing or a placeholder — never the
    /// scan date.
    pub date: Option<SpendDate>,
    /// `None` when the price could not be read.
    pub amount: Option<f64>,
    pub units: u32,
    pub basis: SpendUnitsBasis,
    pub unit_price: Option<f64>,
    /// The receipt's branch, as the app supplied it.
    pub location: Option<SpendStoreRef>,
}

/// One merchant's figures for an item. Never mixed across merchants.
#[derive(uniffi::Record)]
pub struct SpendMerchantPrices {
    pub merchant: String,
    pub purchase_count: u32,
    pub pricing: SpendPricing,
    pub latest: Option<SpendPurchase>,
    /// Unit prices.
    pub lowest: Option<f64>,
    pub highest: Option<f64>,
    pub typical: Option<f64>,
    pub average: Option<f64>,
    /// The same purchases by branch, most recently bought first, the unknown
    /// branch last. Never empty.
    pub locations: Vec<SpendLocationPrices>,
}

/// One merchant's purchases of an item at one branch. No pricing verdict of
/// its own: compare against the merchant's figures, never another branch's.
#[derive(uniffi::Record)]
pub struct SpendLocationPrices {
    /// `None`: receipts whose branch is unknown.
    pub location: Option<SpendStoreRef>,
    /// Distinct receipts.
    pub receipt_count: u32,
    pub last_bought: Option<SpendDate>,
    pub latest: Option<SpendPurchase>,
    /// Unit prices.
    pub lowest: Option<f64>,
    pub highest: Option<f64>,
}

// ---------------------------------------------------------------------------
// Store directory
// ---------------------------------------------------------------------------

/// What core read off a receipt's header: `result.merchantDetails` without its
/// raw lines.
#[derive(uniffi::Record, Clone)]
pub struct SpendStoreDetails {
    pub street_address: Option<String>,
    pub city: Option<String>,
    pub region: Option<String>,
    pub postal_code: Option<String>,
    pub phone_number: Option<String>,
    pub store_number: Option<String>,
}

/// One receipt, projected for [`spend_store_directory`].
#[derive(uniffi::Record)]
pub struct SpendStoreReceipt {
    pub id: String,
    /// `result.merchant`.
    pub merchant: String,
    /// `result.merchantMatch.canonical`.
    pub merchant_family: Option<String>,
    pub details: SpendStoreDetails,
    pub date_iso: Option<String>,
    pub date_is_placeholder: bool,
    /// `result.total`, as printed.
    pub total: String,
    /// Listed as a visit, left out of `spent`.
    pub is_excluded: bool,
}

/// One branch of a merchant.
#[derive(uniffi::Record)]
pub struct SpendStoreLocation {
    /// Unique across the directory. Not for storage: it can change when a
    /// later receipt prints better evidence.
    pub id: String,
    /// As printed; casing is the app's.
    pub label: String,
    pub details: SpendStoreDetails,
    /// Newest first; undated last.
    pub receipt_ids: Vec<String>,
    /// Never a scan date.
    pub last_visit: Option<SpendDate>,
    /// Receipt totals, excluded receipts left out.
    pub spent: f64,
}

/// One merchant and every receipt it printed.
#[derive(uniffi::Record)]
pub struct SpendMerchantStores {
    /// The family, else the printed name, folded: equal to an item key's
    /// `merchant` for the same receipt.
    pub key: String,
    pub merchant: String,
    /// Located or not. Newest first; undated last.
    pub receipt_ids: Vec<String>,
    pub last_visit: Option<SpendDate>,
    pub spent: f64,
    /// Most visited first.
    pub locations: Vec<SpendStoreLocation>,
    /// Receipts that printed nothing to place them by.
    pub unlocated_receipt_ids: Vec<String>,
}

/// Everything known about one item, or one linked product.
#[derive(uniffi::Record)]
pub struct SpendItemHistory {
    pub key: SpendHistoryKey,
    pub name: String,
    /// The item keys with purchases here — what a merge or split works on.
    pub members: Vec<SpendItemKey>,
    /// Newest first; undated last.
    pub purchases: Vec<SpendPurchase>,
    /// The most recent dated purchase with a readable price, at any merchant.
    pub latest: Option<SpendPurchase>,
    pub receipt_count: u32,
    /// Ordered by each merchant's newest purchase.
    pub merchants: Vec<SpendMerchantPrices>,
}

// ---------------------------------------------------------------------------
// Conversions
//
// Mechanical and compiler-checked. Inbound types convert into core's; outbound
// types convert from core's.
// ---------------------------------------------------------------------------

impl From<SpendDate> for core::SpendDate {
    fn from(v: SpendDate) -> Self {
        core::SpendDate::new(v.year, v.month, v.day)
    }
}

impl From<SpendTag> for core::ItemTag {
    fn from(v: SpendTag) -> Self {
        core::ItemTag {
            path: v.path,
            display: v.display,
        }
    }
}

impl From<SpendItem> for core::SpendItem {
    fn from(v: SpendItem) -> Self {
        core::SpendItem {
            description: v.description,
            price: v.price,
            tags: v.tags.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<SpendInput> for core::SpendInput {
    fn from(v: SpendInput) -> Self {
        core::SpendInput {
            id: v.id,
            date_iso: v.date_iso,
            date_is_placeholder: v.date_is_placeholder,
            scanned_on: v.scanned_on.into(),
            is_excluded: v.is_excluded,
            total: v.total,
            tax: v.tax,
            items: v.items.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<SpendCategory> for core::Category {
    fn from(v: SpendCategory) -> Self {
        match v {
            SpendCategory::Root { id } => core::Category::Root(id),
            SpendCategory::Leaf { label } => core::Category::Leaf(label),
        }
    }
}

impl From<core::Leaf> for SpendLeaf {
    fn from(v: core::Leaf) -> Self {
        SpendLeaf {
            label: v.label,
            amount: v.amount,
            item_count: v.item_count,
        }
    }
}

impl From<core::RootGroup> for SpendRootGroup {
    fn from(v: core::RootGroup) -> Self {
        SpendRootGroup {
            id: v.id,
            label: v.label,
            amount: v.amount,
            item_count: v.item_count,
            leaves: v.leaves.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<core::Month> for SpendMonth {
    fn from(v: core::Month) -> Self {
        SpendMonth {
            id: v.id,
            label: v.label,
            year: v.year,
            month: v.month,
            tracked: v.tracked,
            items_total: v.items_total,
            roots: v.roots.into_iter().map(Into::into).collect(),
            tax: v.tax,
            receipt_total: v.receipt_total,
            receipt_count: v.receipt_count,
            excluded_count: v.excluded_count,
            unreadable_price_count: v.unreadable_price_count,
            record_ids: v.record_ids,
            max_leaf_amount: v.max_leaf_amount,
            unaccounted: v.unaccounted,
        }
    }
}

impl From<core::ItemEntry> for SpendItemEntry {
    fn from(v: core::ItemEntry) -> Self {
        SpendItemEntry {
            id: v.id,
            record_id: v.record_id,
            item_index: v.item_index,
            description: v.description,
            price: v.price,
            amount: v.amount,
        }
    }
}

impl From<core::ReceiptGroup> for SpendReceiptGroup {
    fn from(v: core::ReceiptGroup) -> Self {
        SpendReceiptGroup {
            record_id: v.record_id,
            entries: v.entries.into_iter().map(Into::into).collect(),
            amount: v.amount,
            receipt_total: v.receipt_total,
        }
    }
}

impl From<SpendWeekday> for core::Weekday {
    fn from(v: SpendWeekday) -> Self {
        match v {
            SpendWeekday::Sunday => core::Weekday::Sunday,
            SpendWeekday::Monday => core::Weekday::Monday,
            SpendWeekday::Tuesday => core::Weekday::Tuesday,
            SpendWeekday::Wednesday => core::Weekday::Wednesday,
            SpendWeekday::Thursday => core::Weekday::Thursday,
            SpendWeekday::Friday => core::Weekday::Friday,
            SpendWeekday::Saturday => core::Weekday::Saturday,
        }
    }
}

impl From<core::DateRange> for SpendDateRange {
    fn from(v: core::DateRange) -> Self {
        SpendDateRange {
            start: v.start.into(),
            end: v.end.into(),
        }
    }
}

impl From<core::SpendDate> for SpendDate {
    fn from(v: core::SpendDate) -> Self {
        SpendDate {
            year: v.year,
            month: v.month,
            day: v.day,
        }
    }
}

impl From<core::TrendPoint> for SpendTrendPoint {
    fn from(v: core::TrendPoint) -> Self {
        SpendTrendPoint {
            range: v.range.into(),
            amount: v.amount,
        }
    }
}

impl From<core::Trend> for SpendTrend {
    fn from(v: core::Trend) -> Self {
        SpendTrend {
            points: v.points.into_iter().map(Into::into).collect(),
            mean: v.mean,
            delta: v.delta,
            week_to_date: v.week_to_date,
            previous_week_to_date: v.previous_week_to_date,
            week_to_date_range: v.week_to_date_range.into(),
            rolling: v.rolling,
            rolling_range: v.rolling_range.into(),
        }
    }
}

impl From<core::MonthFacts> for SpendMonthFacts {
    fn from(v: core::MonthFacts) -> Self {
        SpendMonthFacts {
            window: v.window.into(),
            days: v.days,
            daily_average: v.daily_average,
            previous_window: v.previous_window.into(),
            previous_total: v.previous_total,
        }
    }
}

impl From<SpendHistoryItem> for history::HistoryItem {
    fn from(v: SpendHistoryItem) -> Self {
        history::HistoryItem {
            description: v.description,
            item_number: v.item_number,
            price: v.price,
            quantity: v.quantity,
            tags: v.tags.into_iter().map(Into::into).collect(),
            is_gift_card: v.is_gift_card,
        }
    }
}

impl From<SpendHistoryReceipt> for history::HistoryReceipt {
    fn from(v: SpendHistoryReceipt) -> Self {
        history::HistoryReceipt {
            id: v.id,
            merchant: v.merchant,
            merchant_family: v.merchant_family,
            date_iso: v.date_iso,
            date_is_placeholder: v.date_is_placeholder,
            location: v.location.map(Into::into),
            items: v.items.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<SpendStoreRef> for history::StoreRef {
    fn from(v: SpendStoreRef) -> Self {
        history::StoreRef {
            id: v.id,
            label: v.label,
        }
    }
}

impl From<history::StoreRef> for SpendStoreRef {
    fn from(v: history::StoreRef) -> Self {
        SpendStoreRef {
            id: v.id,
            label: v.label,
        }
    }
}

impl From<SpendItemKey> for history::ItemKey {
    fn from(v: SpendItemKey) -> Self {
        history::ItemKey {
            merchant: v.merchant,
            identity: match v.kind {
                SpendItemKeyKind::Code => history::Identity::Code(v.value),
                SpendItemKeyKind::Name => history::Identity::Name(v.value),
            },
        }
    }
}

impl From<history::ItemKey> for SpendItemKey {
    fn from(v: history::ItemKey) -> Self {
        let (kind, value) = match v.identity {
            history::Identity::Code(code) => (SpendItemKeyKind::Code, code),
            history::Identity::Name(name) => (SpendItemKeyKind::Name, name),
        };
        SpendItemKey {
            merchant: v.merchant,
            kind,
            value,
        }
    }
}

impl From<SpendProductLink> for history::ProductLink {
    fn from(v: SpendProductLink) -> Self {
        history::ProductLink {
            id: v.id,
            name: v.name,
            members: v.members.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<history::HistoryKey> for SpendHistoryKey {
    fn from(v: history::HistoryKey) -> Self {
        match v {
            history::HistoryKey::Item(key) => SpendHistoryKey::Item { key: key.into() },
            history::HistoryKey::Product(id) => SpendHistoryKey::Product { id },
        }
    }
}

impl From<history::UnitsBasis> for SpendUnitsBasis {
    fn from(v: history::UnitsBasis) -> Self {
        match v {
            history::UnitsBasis::Assumed => SpendUnitsBasis::Assumed,
            history::UnitsBasis::Recorded => SpendUnitsBasis::Recorded,
            history::UnitsBasis::Inferred => SpendUnitsBasis::Inferred,
        }
    }
}

impl From<history::Pricing> for SpendPricing {
    fn from(v: history::Pricing) -> Self {
        match v {
            history::Pricing::Single => SpendPricing::Single,
            history::Pricing::Steady => SpendPricing::Steady,
            history::Pricing::Varies => SpendPricing::Varies,
        }
    }
}

/// Cents to the dollars every other figure on this seam is in.
fn dollars(cents: i64) -> f64 {
    cents as f64 / 100.0
}

impl From<history::Purchase> for SpendPurchase {
    fn from(v: history::Purchase) -> Self {
        SpendPurchase {
            receipt_id: v.receipt_id,
            item_index: v.item_index,
            merchant: v.merchant,
            description: v.description,
            date: v.date.map(Into::into),
            amount: v.amount.map(dollars),
            units: v.units,
            basis: v.basis.into(),
            unit_price: v.unit_price.map(dollars),
            location: v.location.map(Into::into),
        }
    }
}

impl From<history::LocationPrices> for SpendLocationPrices {
    fn from(v: history::LocationPrices) -> Self {
        SpendLocationPrices {
            location: v.location.map(Into::into),
            receipt_count: v.receipt_count,
            last_bought: v.last_bought.map(Into::into),
            latest: v.latest.map(Into::into),
            lowest: v.lowest.map(dollars),
            highest: v.highest.map(dollars),
        }
    }
}

impl From<SpendStoreDetails> for stores::StoreDetails {
    fn from(v: SpendStoreDetails) -> Self {
        stores::StoreDetails {
            street_address: v.street_address,
            city: v.city,
            region: v.region,
            postal_code: v.postal_code,
            phone_number: v.phone_number,
            store_number: v.store_number,
        }
    }
}

impl From<stores::StoreDetails> for SpendStoreDetails {
    fn from(v: stores::StoreDetails) -> Self {
        SpendStoreDetails {
            street_address: v.street_address,
            city: v.city,
            region: v.region,
            postal_code: v.postal_code,
            phone_number: v.phone_number,
            store_number: v.store_number,
        }
    }
}

impl From<SpendStoreReceipt> for stores::VisitReceipt {
    fn from(v: SpendStoreReceipt) -> Self {
        stores::VisitReceipt {
            id: v.id,
            merchant: v.merchant,
            merchant_family: v.merchant_family,
            details: v.details.into(),
            date_iso: v.date_iso,
            date_is_placeholder: v.date_is_placeholder,
            total: v.total,
            excluded: v.is_excluded,
        }
    }
}

impl From<stores::StoreLocation> for SpendStoreLocation {
    fn from(v: stores::StoreLocation) -> Self {
        SpendStoreLocation {
            id: v.id,
            label: v.label,
            details: v.details.into(),
            receipt_ids: v.receipt_ids,
            last_visit: v.last_visit.map(Into::into),
            spent: dollars(v.spent),
        }
    }
}

impl From<stores::MerchantStores> for SpendMerchantStores {
    fn from(v: stores::MerchantStores) -> Self {
        SpendMerchantStores {
            key: v.key,
            merchant: v.merchant,
            receipt_ids: v.receipt_ids,
            last_visit: v.last_visit.map(Into::into),
            spent: dollars(v.spent),
            locations: v.locations.into_iter().map(Into::into).collect(),
            unlocated_receipt_ids: v.unlocated_receipt_ids,
        }
    }
}

impl From<history::MerchantPrices> for SpendMerchantPrices {
    fn from(v: history::MerchantPrices) -> Self {
        SpendMerchantPrices {
            merchant: v.merchant,
            purchase_count: v.purchase_count,
            pricing: v.pricing.into(),
            latest: v.latest.map(Into::into),
            lowest: v.lowest.map(dollars),
            highest: v.highest.map(dollars),
            typical: v.typical.map(dollars),
            average: v.average.map(dollars),
            locations: v.locations.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<history::ItemHistory> for SpendItemHistory {
    fn from(v: history::ItemHistory) -> Self {
        SpendItemHistory {
            key: v.key.into(),
            name: v.name,
            members: v.members.into_iter().map(Into::into).collect(),
            purchases: v.purchases.into_iter().map(Into::into).collect(),
            latest: v.latest.map(Into::into),
            receipt_count: v.receipt_count,
            merchants: v.merchants.into_iter().map(Into::into).collect(),
        }
    }
}

fn to_core_records(records: Vec<SpendInput>) -> Vec<core::SpendInput> {
    records.into_iter().map(Into::into).collect()
}

// ---------------------------------------------------------------------------
// Exported functions
//
// Prefixed `spend_` so the call site reads unambiguously next to the parse
// core's own functions, which share a module in Swift and a wildcard import in
// Kotlin.
// ---------------------------------------------------------------------------

/// The calendar month a record belongs to: its own receipt date, unless that is
/// missing, a placeholder or unparseable, in which case its scan date steps in.
#[uniffi::export]
pub fn spend_month_id(record: SpendInput) -> String {
    core::month_id(&record.into())
}

/// Every month with at least one record, newest first.
#[uniffi::export]
pub fn spend_month_ids(records: Vec<SpendInput>) -> Vec<String> {
    core::month_ids(&to_core_records(records))
}

/// The current calendar month's id. The caller supplies "today".
#[uniffi::export]
pub fn spend_current_month_id(today: SpendDate) -> String {
    core::current_month_id(today.into())
}

/// The month a screen opens on: the newest one with receipts, falling back to
/// the current calendar month. Deliberately not "the current month" — a screen
/// opening on a $0.00 month because the last receipt was in September shows
/// nothing and looks broken.
#[uniffi::export]
pub fn spend_default_month_id(records: Vec<SpendInput>, today: SpendDate) -> String {
    core::default_month_id(&to_core_records(records), today.into())
}

/// `"2026-07"` → `"July 2026"`, or the id unchanged if it isn't a month id.
#[uniffi::export]
pub fn spend_month_label(id: String) -> String {
    core::month_label(&id)
}

/// Everything a month adds up to.
#[uniffi::export]
pub fn spend_month(id: String, records: Vec<SpendInput>) -> SpendMonth {
    core::month(&id, &to_core_records(records)).into()
}

/// Every item under `category`, in record order and printed order within a
/// receipt. Excluded receipts are left out, matching every other figure.
#[uniffi::export]
pub fn spend_items(category: SpendCategory, records: Vec<SpendInput>) -> Vec<SpendItemEntry> {
    core::items(&category.into(), &to_core_records(records))
        .into_iter()
        .map(Into::into)
        .collect()
}

/// [`spend_items`], grouped by the receipt each item was printed on.
#[uniffi::export]
pub fn spend_receipt_groups(
    category: SpendCategory,
    records: Vec<SpendInput>,
) -> Vec<SpendReceiptGroup> {
    core::receipt_groups(&category.into(), &to_core_records(records))
        .into_iter()
        .map(Into::into)
        .collect()
}

/// A printed price as a number, or `None` when it can't be read.
#[uniffi::export]
pub fn spend_price_value(raw: String) -> Option<f64> {
    core::price_value(&raw)
}

/// The item's display leaf — the last tag with authored wording.
#[uniffi::export]
pub fn spend_leaf_label(tags: Vec<SpendTag>) -> String {
    let tags: Vec<core::ItemTag> = tags.into_iter().map(Into::into).collect();
    core::leaf_label(&tags)
}

/// Root tags the rule corpus declares: first path segment only, in corpus
/// order, de-duplicated. What the budget root picker offers.
#[uniffi::export]
pub fn spend_declared_roots(tags: Vec<SpendTag>) -> Vec<String> {
    let tags: Vec<core::ItemTag> = tags.into_iter().map(Into::into).collect();
    core::declared_roots(&tags)
}

/// The budget target's root: the stored choice if the corpus still declares it,
/// else `"grocery"` if that is declared, else whatever is declared first.
///
/// Only the rule is here; where the choice is stored stays platform.
#[uniffi::export]
pub fn spend_resolve_budget_root(stored: Option<String>, declared: Vec<String>) -> String {
    core::resolve_budget_root(stored.as_deref(), &declared)
}

/// The weekly trend for `scope` — the home chart, and the Spending screen's
/// scoped week-over-week card, in one call.
///
/// `scope` of `None` means all spending, and is **items plus tax** so it agrees
/// with `SpendMonth::tracked`, the headline the home chart sits under. A
/// category scope is items alone, because tax is not attributable to one.
///
/// `first_weekday` is a [`SpendWeekday`]. Swift maps
/// `Calendar.current.firstWeekday` onto it, Kotlin maps
/// `WeekFields.firstDayOfWeek`; each conversion is a switch over seven named
/// cases, so neither can silently disagree with the other about a number.
///
/// One call rather than four: both apps rebuild the summary on every render and
/// cross this seam with the whole record list each time, so the number of
/// crossings per frame is the thing worth keeping down.
#[uniffi::export]
pub fn spend_trend(
    records: Vec<SpendInput>,
    scope: Option<SpendCategory>,
    today: SpendDate,
    first_weekday: SpendWeekday,
    weeks: u32,
    rolling_days: u32,
) -> SpendTrend {
    let scope = scope.map(core::Category::from);
    core::trend(
        &to_core_records(records),
        scope.as_ref(),
        today.into(),
        first_weekday.into(),
        weeks,
        rolling_days,
    )
    .into()
}

/// The daily average and the previous-month-to-date figure for `id`.
///
/// Takes `today` for the same reason [`spend_trend`] does: this crate has no
/// clock, and resolving an instant to a local calendar date needs a timezone
/// database and the offset in force at that instant, which the platform already
/// has. Both windows come back so the view can *name* them ("Aug 1–21",
/// "Jul 1–21") without re-deriving a month boundary in its own date library.
#[uniffi::export]
pub fn spend_month_facts(
    id: String,
    records: Vec<SpendInput>,
    today: SpendDate,
) -> SpendMonthFacts {
    core::month_facts(&id, &to_core_records(records), today.into()).into()
}

/// Sentinel root for items the classifier left untagged, exposed so a caller can
/// recognise the group rather than string-matching `"uncategorized"`.
#[uniffi::export]
pub fn spend_uncategorized_root() -> String {
    core::UNCATEGORIZED_ROOT.to_string()
}

/// The budget root used when nothing is stored and nothing better is declared.
#[uniffi::export]
pub fn spend_fallback_budget_root() -> String {
    core::FALLBACK_BUDGET_ROOT.to_string()
}

/// Every item bought across `receipts` whose history matches `query`, most
/// recently bought first. An empty `query` is every item.
///
/// One call, query included, so a search box costs one crossing per keystroke
/// rather than a build plus a filter. Cache the empty-query result per store
/// revision, as the spend screens do: the Items list must not rebuild it per
/// view-property access.
///
/// `links` are the user's merges and renames, as the app stored them. Nothing
/// on this side remembers a previous call.
#[uniffi::export]
pub fn spend_price_history(
    receipts: Vec<SpendHistoryReceipt>,
    links: Vec<SpendProductLink>,
    query: String,
) -> Vec<SpendItemHistory> {
    let receipts: Vec<history::HistoryReceipt> = receipts.into_iter().map(Into::into).collect();
    let links: Vec<history::ProductLink> = links.into_iter().map(Into::into).collect();
    history::price_history(&receipts, &links)
        .into_iter()
        .filter(|h| history::matches(h, &query))
        .map(Into::into)
        .collect()
}

/// Every merchant in `receipts` with the branches its receipts came from, most
/// visited first, keeping merchants whose name or any branch's details contain
/// `query` (case and spacing ignored; empty keeps all).
///
/// One call builds the whole directory: cache it per store revision and filter
/// the cached result for a search rather than calling again per keystroke.
#[uniffi::export]
pub fn spend_store_directory(
    receipts: Vec<SpendStoreReceipt>,
    query: String,
) -> Vec<SpendMerchantStores> {
    let receipts: Vec<stores::VisitReceipt> = receipts.into_iter().map(Into::into).collect();
    stores::store_directory(&receipts)
        .into_iter()
        .filter(|m| stores::matches(m, &query))
        .map(Into::into)
        .collect()
}
