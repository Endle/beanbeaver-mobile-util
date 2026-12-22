//! Which store a receipt came from: the merchant, and the branch when the
//! receipt printed enough of its address to tell.
//!
//! [`store_directory`] is one pure function from receipts to merchants, each
//! with the locations its receipts came from. No storage, no clock, no network,
//! no UniFFI: the apps cache the result per store revision, the way they already
//! treat `spend-core` and `price-history`.
//!
//! # A merchant is its family, else its printed name
//!
//! [`merchant_key`]: the family core recognised when there is one, else the
//! display merchant, uppercased with whitespace collapsed. This is the same rule
//! `price-history` keys items by, so a merchant here and an item's merchant
//! there are the same string.
//!
//! # A location is whatever the receipts share
//!
//! Core reads a branch's details off the receipt header: store number, street,
//! city, postal code, phone. Each is OCR output, so any of them can be missing
//! or misread on one receipt and right on the next. No single field is printed
//! by every merchant either: a warehouse club or a liquor chain prints a store
//! number, most independent grocers do not.
//!
//! So within one merchant, two receipts are **the same location when they share
//! any one piece of [`Evidence`]**: an equal store number, postal code, phone
//! number, or street ([`street_key`]). Sharing is transitive, so a receipt that
//! printed only a phone joins the receipts that printed that phone and a street.
//!
//! What keeps that from merging two branches:
//!
//! - **It never crosses merchants.** Malls put several merchants on one postal
//!   code and street; that evidence only ever links receipts of one merchant.
//! - **Toll-free numbers are not evidence.** A chain's customer line (`1-866-…`)
//!   is printed by every branch.
//! - **A street needs a house number**, and two streets only match on an equal
//!   number. The name may differ by one character, because OCR reads
//!   `MAPLETON` as `HAPLETON`; see [`same_street`].
//!
//! Measured on the private corpus (243 receipts, live OCR, core `945f4a8`,
//! 2026-12-21), each location checked against the postal code or street its
//! fixtures record:
//!
//! | | |
//! |---|---|
//! | receipts with usable evidence | 232 of 243 |
//! | locations | 51 (5 phone- or store-number-only, with no fixture address to check) |
//! | receipts grouped with another branch's | 0 |
//! | fixture branches spread over two locations | 0 |
//!
//! Before the one-edit street rule and the house-number rule in [`street_key`],
//! two branches were each spread over two locations (one letter of a street
//! name misread, and a stray number read as the house number). A split costs a
//! branch that reads as two rows; a wrong merge would put one store's purchases
//! under another's address, so the rules err toward splitting.
//!
//! **What this cannot fix is the merchant.** One chain whose header reads three
//! ways with no family to fold them (`ACME`, `AC ME`, a franchisee's
//! name) is three merchants here, each with its own locations. That is core's
//! `default_merchant_families.toml` to solve, not a location rule.
//!
//! # Not a geocoder
//!
//! A location is the evidence its receipts printed and nothing more. Nothing
//! here validates an address, looks up a store directory or turns a street into
//! coordinates; core's `merchant_details` makes the same promise.

use std::collections::{BTreeMap, HashMap};

pub use spend_core::SpendDate;
use spend_core::{parse_iso_date, price_value};

// ---------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------

/// What core read off a receipt's header — `result.merchantDetails`, minus the
/// raw lines it was read from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoreDetails {
    pub street_address: Option<String>,
    pub city: Option<String>,
    pub region: Option<String>,
    pub postal_code: Option<String>,
    pub phone_number: Option<String>,
    pub store_number: Option<String>,
}

/// One scanned receipt, projected down to what the directory reads.
#[derive(Debug, Clone)]
pub struct VisitReceipt {
    pub id: String,
    /// `result.merchant` — the display merchant.
    pub merchant: String,
    /// `result.merchantMatch.canonical`.
    pub merchant_family: Option<String>,
    pub details: StoreDetails,
    /// `result.date`, ISO `YYYY-MM-DD`.
    pub date_iso: Option<String>,
    pub date_is_placeholder: bool,
    /// `result.total`, as printed.
    pub total: String,
    /// Kept out of spending totals. Still a visit: it is listed, not summed.
    pub excluded: bool,
}

// ---------------------------------------------------------------------------
// Outputs
// ---------------------------------------------------------------------------

/// One branch of a merchant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreLocation {
    /// Unique across the whole directory: the merchant key and one piece of the
    /// location's evidence. Stable while that evidence is, but not persisted
    /// anywhere — a later receipt that prints a store number can change it.
    pub id: String,
    /// A street with its city, else `Store #…`, else the postal code, else the
    /// phone. As printed: casing is the caller's.
    pub label: String,
    /// Each field's most common reading across the location's receipts; the
    /// newest wins a tie.
    pub details: StoreDetails,
    /// Newest first; undated last.
    pub receipt_ids: Vec<String>,
    /// The newest printed date. Never a scan date.
    pub last_visit: Option<SpendDate>,
    /// Cents, over receipts that are not excluded and whose total reads.
    pub spent: i64,
}

/// One merchant and every receipt it printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MerchantStores {
    /// See [`merchant_key`].
    pub key: String,
    /// The family when there was one, else the display merchant: the most
    /// common, newest on a tie.
    pub merchant: String,
    /// Every receipt, located or not. Newest first; undated last.
    pub receipt_ids: Vec<String>,
    pub last_visit: Option<SpendDate>,
    /// Cents, as [`StoreLocation::spent`].
    pub spent: i64,
    /// Most visited first.
    pub locations: Vec<StoreLocation>,
    /// Receipts that printed no usable evidence. Newest first.
    pub unlocated_receipt_ids: Vec<String>,
}

// ---------------------------------------------------------------------------
// Keys and evidence
// ---------------------------------------------------------------------------

/// The family when present, else the display merchant; uppercased,
/// whitespace runs collapsed, trimmed. Equal to `price-history`'s item
/// merchant for the same receipt.
pub fn merchant_key(merchant: &str, family: Option<&str>) -> String {
    fold(display_merchant(merchant, family))
}

fn display_merchant<'a>(merchant: &'a str, family: Option<&'a str>) -> &'a str {
    family
        .filter(|family| !family.trim().is_empty())
        .unwrap_or(merchant)
        .trim()
}

fn fold(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase()
}

/// One thing a receipt printed that names its branch. Declared in the order a
/// location's id prefers them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Evidence {
    /// Letters and digits, uppercased, leading zeros dropped: `0590` and `590`
    /// are one store.
    Store(String),
    /// Letters and digits, uppercased: a Canadian code (`L3P1W2`) or the
    /// five-digit part of a US ZIP.
    Postal(String),
    /// Ten digits, country code dropped. Never toll-free.
    Phone(String),
    Street(StreetKey),
}

impl Evidence {
    fn id_part(&self) -> String {
        match self {
            Evidence::Store(v) => format!("S:{v}"),
            Evidence::Postal(v) => format!("P:{v}"),
            Evidence::Phone(v) => format!("T:{v}"),
            Evidence::Street(k) => format!("A:{} {}", k.number, k.name),
        }
    }
}

/// A street reduced to what identifies it: its house number and up to two
/// words of its name. See [`street_key`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StreetKey {
    pub number: String,
    pub name: String,
}

/// North American toll-free area codes. A chain prints its customer line on
/// every branch's receipt, so a toll-free number names the chain, not a store.
const TOLL_FREE: [&str; 7] = ["800", "833", "844", "855", "866", "877", "888"];

/// Words that end a street name. Their spelling varies (`ROAD`, `RD`, `RD.`)
/// and they carry no identity once a name precedes them.
const STREET_TYPES: [&str; 33] = [
    "ST",
    "STREET",
    "AVE",
    "AVENUE",
    "AV",
    "RD",
    "ROAD",
    "DR",
    "DRIVE",
    "BLVD",
    "BOULEVARD",
    "CIR",
    "CIRCLE",
    "CRES",
    "CRESCENT",
    "CT",
    "COURT",
    "WAY",
    "PKWY",
    "PARKWAY",
    "LANE",
    "LN",
    "PL",
    "PLACE",
    "SQ",
    "SQUARE",
    "TRAIL",
    "TRL",
    "TERRACE",
    "GATE",
    "GT",
    "CRT",
    "HTS",
];

/// Compass words, dropped wherever they fall: `HIGHWAY 12 EAST`, `HWY 12 E`.
const DIRECTIONS: [&str; 8] = ["E", "EAST", "W", "WEST", "N", "NORTH", "S", "SOUTH"];

/// Words after which nothing names the street any more.
const UNIT_WORDS: [&str; 4] = ["UNIT", "SUITE", "STE", "APT"];

/// Spellings folded to one before comparing.
fn abbreviate(word: &str) -> &str {
    match word {
        "HIGHWAY" | "HIWAY" => "HWY",
        "SAINT" => "ST",
        other => other,
    }
}

fn is_number(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit())
}

/// The house number and the first words of the name, or `None` when the street
/// has no number followed by a name.
///
/// The house number is the digits **immediately before the first word with a
/// letter in it** that has digits before it: in `065 310 BIRCH AVE` that is
/// `310`, not the stray `065` OCR put in front. The name is at most two words
/// after it, with compass words dropped, `HIGHWAY` read as `HWY`, and stopping
/// at a street type (`AVE`, `ROAD`) or a unit (`UNIT 17`). A type word in first
/// place is part of the name: `12 ST. CLAIR AVENUE` → `12` / `ST CLAIR`.
pub fn street_key(street: &str) -> Option<StreetKey> {
    let upper = street.to_uppercase();
    let words: Vec<&str> = upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let start = (1..words.len())
        .find(|&i| words[i].bytes().any(|b| b.is_ascii_alphabetic()) && is_number(words[i - 1]))?;
    let number = words[start - 1].trim_start_matches('0');
    if number.is_empty() {
        return None;
    }
    let mut name: Vec<&str> = Vec::new();
    for &word in &words[start..] {
        let word = abbreviate(word);
        if UNIT_WORDS.contains(&word) {
            break;
        }
        if !name.is_empty() && STREET_TYPES.contains(&word) {
            break;
        }
        if DIRECTIONS.contains(&word) && !name.is_empty() {
            continue;
        }
        name.push(word);
        if name.len() == 2 {
            break;
        }
    }
    if name.is_empty() {
        return None;
    }
    Some(StreetKey {
        number: number.to_owned(),
        name: name.join(" "),
    })
}

/// Everything in `details` that names a branch.
pub fn evidence(details: &StoreDetails) -> Vec<Evidence> {
    let mut out = Vec::new();
    let alnum = |s: &str| -> String {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .flat_map(|c| c.to_uppercase())
            .collect()
    };
    if let Some(store) = details.store_number.as_deref() {
        let store = alnum(store);
        let store = store.trim_start_matches('0');
        if !store.is_empty() {
            out.push(Evidence::Store(store.to_owned()));
        }
    }
    if let Some(postal) = details.postal_code.as_deref() {
        let postal = alnum(postal);
        let canadian = postal.len() == 6
            && postal.bytes().enumerate().all(|(i, b)| {
                (i % 2 == 0 && b.is_ascii_alphabetic()) || (i % 2 == 1 && b.is_ascii_digit())
            });
        if canadian {
            out.push(Evidence::Postal(postal));
        } else if (postal.len() == 5 || postal.len() == 9) && is_number(&postal) {
            out.push(Evidence::Postal(postal[..5].to_owned()));
        }
    }
    if let Some(phone) = details.phone_number.as_deref() {
        let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
        let digits = match digits.len() {
            11 if digits.starts_with('1') => &digits[1..],
            _ => digits.as_str(),
        };
        if digits.len() == 10 && !TOLL_FREE.contains(&&digits[..3]) {
            out.push(Evidence::Phone(digits.to_owned()));
        }
    }
    if let Some(key) = details.street_address.as_deref().and_then(street_key) {
        out.push(Evidence::Street(key));
    }
    out
}

/// Two streets are one when their house numbers are equal and their names are
/// equal, or — both at least four characters — one edit apart. A single OCR
/// slip (`MAPLETON` / `HAPLETON`, `BIRCHWOOD` / `B1RCHWOOD`) should not open a
/// second branch at one address; a short name has too few letters for an edit
/// to be a slip rather than another street.
pub fn same_street(a: &StreetKey, b: &StreetKey) -> bool {
    if a.number != b.number {
        return false;
    }
    if a.name == b.name {
        return true;
    }
    a.name.len() >= 4 && b.name.len() >= 4 && within_one_edit(&a.name, &b.name)
}

fn within_one_edit(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    if long.len() - short.len() > 1 {
        return false;
    }
    let prefix = short
        .iter()
        .zip(long.iter())
        .take_while(|(x, y)| x == y)
        .count();
    if short.len() == long.len() {
        short[prefix + 1..] == long[prefix + 1..]
    } else {
        short[prefix..] == long[prefix + 1..]
    }
}

// ---------------------------------------------------------------------------
// Building
// ---------------------------------------------------------------------------

/// The date a receipt's visit happened, or `None`. Never the scan date.
fn visit_date(receipt: &VisitReceipt) -> Option<SpendDate> {
    if receipt.date_is_placeholder {
        return None;
    }
    receipt.date_iso.as_deref().and_then(parse_iso_date)
}

fn cents(raw: &str) -> Option<i64> {
    let cents = (price_value(raw)? * 100.0).round();
    (cents.abs() < 9.0e15).then_some(cents as i64)
}

fn spent(receipts: &[&VisitReceipt]) -> i64 {
    receipts
        .iter()
        .filter(|r| !r.excluded)
        .filter_map(|r| cents(&r.total))
        .sum()
}

/// Newest first, undated last, id breaking a tie.
fn newest_first(a: &VisitReceipt, b: &VisitReceipt) -> std::cmp::Ordering {
    let (da, db) = (visit_date(a), visit_date(b));
    (da.is_none(), std::cmp::Reverse(da), &a.id).cmp(&(db.is_none(), std::cmp::Reverse(db), &b.id))
}

/// The most common value; the first among equally common ones.
fn most_common<'a>(values: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let values: Vec<&str> = values.collect();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for value in &values {
        *counts.entry(value).or_default() += 1;
    }
    let top = counts.values().copied().max()?;
    values.into_iter().find(|value| counts[value] == top)
}

fn representative(receipts: &[&VisitReceipt]) -> StoreDetails {
    let pick = |field: fn(&StoreDetails) -> &Option<String>| -> Option<String> {
        most_common(
            receipts
                .iter()
                .filter_map(|r| field(&r.details).as_deref())
                .map(str::trim)
                .filter(|v| !v.is_empty()),
        )
        .map(str::to_owned)
    };
    StoreDetails {
        street_address: pick(|d| &d.street_address),
        city: pick(|d| &d.city),
        region: pick(|d| &d.region),
        postal_code: pick(|d| &d.postal_code),
        phone_number: pick(|d| &d.phone_number),
        store_number: pick(|d| &d.store_number),
    }
}

fn label(details: &StoreDetails) -> String {
    if let Some(street) = &details.street_address {
        return match &details.city {
            Some(city) => format!("{street}, {city}"),
            None => street.clone(),
        };
    }
    if let Some(store) = &details.store_number {
        return format!("Store #{store}");
    }
    details
        .postal_code
        .clone()
        .or_else(|| details.phone_number.clone())
        .unwrap_or_default()
}

struct UnionFind(Vec<usize>);

impl UnionFind {
    fn find(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b)] = a.min(b);
        }
    }
}

/// `receipts` are one merchant's, newest first.
fn locations(key: &str, receipts: &[&VisitReceipt]) -> (Vec<StoreLocation>, Vec<String>) {
    let evidence: Vec<Vec<Evidence>> = receipts.iter().map(|r| evidence(&r.details)).collect();
    let mut sets = UnionFind((0..receipts.len()).collect());
    let mut owner: HashMap<&Evidence, usize> = HashMap::new();
    let mut streets: Vec<(&StreetKey, usize)> = Vec::new();
    for (i, found) in evidence.iter().enumerate() {
        for item in found {
            if let Some(&j) = owner.get(item) {
                sets.union(i, j);
            } else {
                owner.insert(item, i);
            }
            if let Evidence::Street(street) = item {
                for &(other, j) in &streets {
                    if same_street(street, other) {
                        sets.union(i, j);
                    }
                }
                streets.push((street, i));
            }
        }
    }

    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut unlocated = Vec::new();
    for i in 0..receipts.len() {
        if evidence[i].is_empty() {
            unlocated.push(receipts[i].id.clone());
        } else {
            let root = sets.find(i);
            groups.entry(root).or_default().push(i);
        }
    }

    let mut out: Vec<StoreLocation> = groups
        .into_values()
        .map(|members| {
            let here: Vec<&VisitReceipt> = members.iter().map(|&i| receipts[i]).collect();
            // The id: the evidence kind ranked first, and its most common
            // reading. Each reading belongs to one location, so ids are unique.
            let mut all: Vec<&Evidence> = members.iter().flat_map(|&i| &evidence[i]).collect();
            all.sort();
            let kind = std::mem::discriminant(all[0]);
            let ids: Vec<String> = all
                .iter()
                .filter(|e| std::mem::discriminant(**e) == kind)
                .map(|e| e.id_part())
                .collect();
            let best = most_common(ids.iter().map(String::as_str)).unwrap_or_default();
            let details = representative(&here);
            StoreLocation {
                id: format!("{key}|{best}"),
                label: label(&details),
                details,
                receipt_ids: here.iter().map(|r| r.id.clone()).collect(),
                last_visit: here.iter().find_map(|r| visit_date(r)),
                spent: spent(&here),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.receipt_ids
            .len()
            .cmp(&a.receipt_ids.len())
            .then_with(|| {
                (b.last_visit.is_some(), b.last_visit).cmp(&(a.last_visit.is_some(), a.last_visit))
            })
            .then_with(|| a.id.cmp(&b.id))
    });
    (out, unlocated)
}

/// Every merchant in `receipts`, most visited first, each with its locations.
///
/// Total: no input makes this fail. A receipt with no usable evidence is still
/// one of its merchant's receipts; it is listed as unlocated.
pub fn store_directory(receipts: &[VisitReceipt]) -> Vec<MerchantStores> {
    let mut by_merchant: HashMap<String, Vec<&VisitReceipt>> = HashMap::new();
    for receipt in receipts {
        let key = merchant_key(&receipt.merchant, receipt.merchant_family.as_deref());
        by_merchant.entry(key).or_default().push(receipt);
    }
    let mut out: Vec<MerchantStores> = by_merchant
        .into_iter()
        .map(|(key, mut here)| {
            here.sort_by(|a, b| newest_first(a, b));
            let merchant = most_common(
                here.iter()
                    .map(|r| display_merchant(&r.merchant, r.merchant_family.as_deref())),
            )
            .unwrap_or_default()
            .to_owned();
            let (locations, unlocated_receipt_ids) = locations(&key, &here);
            MerchantStores {
                merchant,
                receipt_ids: here.iter().map(|r| r.id.clone()).collect(),
                last_visit: here.iter().find_map(|r| visit_date(r)),
                spent: spent(&here),
                locations,
                unlocated_receipt_ids,
                key,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.receipt_ids
            .len()
            .cmp(&a.receipt_ids.len())
            .then_with(|| {
                (b.last_visit.is_some(), b.last_visit).cmp(&(a.last_visit.is_some(), a.last_visit))
            })
            .then_with(|| a.key.cmp(&b.key))
    });
    out
}

/// Whether `query` appears in the merchant's name or any location's details —
/// case and spacing ignored. An empty query matches everything.
pub fn matches(stores: &MerchantStores, query: &str) -> bool {
    let query = fold(query);
    fold(&stores.merchant).contains(&query)
        || stores.key.contains(&query)
        || stores.locations.iter().any(|l| location_matches(l, &query))
}

/// Whether `query` appears in the location's label or any of its details.
pub fn location_matches(location: &StoreLocation, query: &str) -> bool {
    let query = fold(query);
    let d = &location.details;
    std::iter::once(Some(&location.label))
        .chain([
            d.street_address.as_ref(),
            d.city.as_ref(),
            d.postal_code.as_ref(),
            d.phone_number.as_ref(),
            d.store_number.as_ref(),
        ])
        .flatten()
        .any(|text| fold(text).contains(&query))
}
