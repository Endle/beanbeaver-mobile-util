//! The store-directory seam. The grouping rules are `store-locations`' and
//! tested there; what can go wrong here is a hand-copied field landing in its
//! neighbour, and the two crates disagreeing about what a merchant is. Every
//! detail below is distinct, so a swapped pair fails. All invented.

use bb_mobile_ffi::{
    spend_price_history, spend_store_directory, SpendHistoryItem, SpendHistoryKey,
    SpendHistoryReceipt, SpendStoreDetails, SpendStoreReceipt, SpendStoreRef, SpendTag,
};

fn details(street: &str, store: &str) -> SpendStoreDetails {
    SpendStoreDetails {
        street_address: Some(street.into()),
        city: Some("Springfield".into()),
        region: Some("ON".into()),
        postal_code: Some("K1A 0B1".into()),
        phone_number: Some("613-555-0101".into()),
        store_number: Some(store.into()),
    }
}

fn receipt(
    id: &str,
    merchant: &str,
    family: Option<&str>,
    iso: &str,
    total: &str,
) -> SpendStoreReceipt {
    SpendStoreReceipt {
        id: id.into(),
        merchant: merchant.into(),
        merchant_family: family.map(Into::into),
        details: details("120 Maple Grove Rd", "0412"),
        date_iso: Some(iso.into()),
        date_is_placeholder: false,
        total: total.into(),
        is_excluded: false,
    }
}

#[test]
fn every_field_crosses_to_its_own_slot() {
    let mut excluded = receipt("b", "Acme", None, "2026-01-02", "99.00");
    excluded.is_excluded = true;
    let mut unlocated = receipt("c", "Acme", None, "2026-01-01", "1.50");
    unlocated.details = SpendStoreDetails {
        street_address: None,
        city: None,
        region: None,
        postal_code: None,
        phone_number: None,
        store_number: None,
    };
    let directory = spend_store_directory(
        vec![
            receipt("a", "Acme", None, "2026-01-03", "12.34"),
            excluded,
            unlocated,
        ],
        String::new(),
    );
    assert_eq!(directory.len(), 1);
    let acme = &directory[0];
    assert_eq!(acme.key, "ACME");
    assert_eq!(acme.merchant, "Acme");
    assert_eq!(acme.receipt_ids, ["a", "b", "c"]);
    assert_eq!(acme.unlocated_receipt_ids, ["c"]);
    assert_eq!(acme.spent, 13.84);
    let last = acme.last_visit.as_ref().unwrap();
    assert_eq!((last.year, last.month, last.day), (2026, 1, 3));

    let location = &acme.locations[0];
    assert_eq!(location.id, "ACME|S:412");
    assert_eq!(location.label, "120 Maple Grove Rd, Springfield");
    assert_eq!(location.receipt_ids, ["a", "b"]);
    assert_eq!(location.spent, 12.34);
    let d = &location.details;
    assert_eq!(d.street_address.as_deref(), Some("120 Maple Grove Rd"));
    assert_eq!(d.city.as_deref(), Some("Springfield"));
    assert_eq!(d.region.as_deref(), Some("ON"));
    assert_eq!(d.postal_code.as_deref(), Some("K1A 0B1"));
    assert_eq!(d.phone_number.as_deref(), Some("613-555-0101"));
    assert_eq!(d.store_number.as_deref(), Some("0412"));
}

#[test]
fn the_query_keeps_merchants_whose_name_or_branches_match() {
    let receipts = || {
        vec![
            receipt("a", "Acme", None, "2026-01-02", "1.00"),
            SpendStoreReceipt {
                details: details("8 Harbour St", "77"),
                ..receipt("b", "Bolt", None, "2026-01-01", "1.00")
            },
        ]
    };
    let keys = |query: &str| -> Vec<String> {
        spend_store_directory(receipts(), query.into())
            .into_iter()
            .map(|m| m.key)
            .collect()
    };
    assert_eq!(keys("").len(), 2);
    assert_eq!(keys("harbour"), ["BOLT"]);
    assert_eq!(keys("acme"), ["ACME"]);
    assert!(keys("nowhere").is_empty());
}

/// The directory's merchant key and price history's item merchant are two
/// implementations of one rule. A drift would make "items bought here" empty
/// for every merchant whose family and printed name differ.
#[test]
fn a_directory_location_threads_into_price_history_under_the_same_merchant() {
    let store = receipt(
        "a",
        "ACME FOODS(Downtown)",
        Some("Acme Foods"),
        "2026-01-03",
        "4.00",
    );
    let directory = spend_store_directory(vec![store], String::new());
    let merchant = &directory[0];
    let location = &merchant.locations[0];
    assert_eq!(merchant.key, "ACME FOODS");

    let history = spend_price_history(
        vec![SpendHistoryReceipt {
            id: "a".into(),
            merchant: "ACME FOODS(Downtown)".into(),
            merchant_family: Some("Acme Foods".into()),
            date_iso: Some("2026-01-03".into()),
            date_is_placeholder: false,
            location: Some(SpendStoreRef {
                id: location.id.clone(),
                label: location.label.clone(),
            }),
            items: vec![SpendHistoryItem {
                description: "TEA".into(),
                item_number: None,
                price: "4.00".into(),
                quantity: 1,
                tags: vec![SpendTag {
                    path: "grocery".into(),
                    display: "Grocery".into(),
                }],
                is_gift_card: false,
            }],
        }],
        vec![],
        String::new(),
    );
    let tea = &history[0];
    let SpendHistoryKey::Item { key } = &tea.key else {
        panic!("expected an item key")
    };
    assert_eq!(key.merchant, merchant.key);
    assert_eq!(
        tea.purchases[0].location.as_ref().map(|l| l.id.as_str()),
        Some(location.id.as_str())
    );
    let by_branch = &tea.merchants[0].locations;
    assert_eq!(by_branch.len(), 1);
    assert_eq!(
        by_branch[0].location.as_ref().map(|l| l.label.as_str()),
        Some("120 Maple Grove Rd, Springfield")
    );
    assert_eq!(by_branch[0].receipt_count, 1);
    assert_eq!(
        (by_branch[0].lowest, by_branch[0].highest),
        (Some(4.0), Some(4.0))
    );
    let last = by_branch[0].last_bought.as_ref().unwrap();
    assert_eq!((last.year, last.month, last.day), (2026, 1, 3));
    assert_eq!(
        by_branch[0].latest.as_ref().map(|p| p.receipt_id.as_str()),
        Some("a")
    );
}
