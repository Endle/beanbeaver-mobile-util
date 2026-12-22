//! The specification for [`store_directory`]: which receipts are one merchant,
//! and which of a merchant's receipts are one branch.
//!
//! Every merchant, address and phone number here is invented. The rules were
//! measured on the private receipt corpus (see the crate docs); its receipts
//! stay private.

use store_locations::{
    evidence, location_matches, matches, merchant_key, same_street, store_directory, street_key,
    Evidence, MerchantStores, SpendDate, StoreDetails, StreetKey, VisitReceipt,
};

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn details(
    street: Option<&str>,
    postal: Option<&str>,
    phone: Option<&str>,
    store: Option<&str>,
) -> StoreDetails {
    StoreDetails {
        street_address: street.map(Into::into),
        city: street.map(|_| "SPRINGFIELD".into()),
        region: None,
        postal_code: postal.map(Into::into),
        phone_number: phone.map(Into::into),
        store_number: store.map(Into::into),
    }
}

fn visit(id: &str, merchant: &str, iso: &str, details: StoreDetails) -> VisitReceipt {
    VisitReceipt {
        id: id.into(),
        merchant: merchant.into(),
        merchant_family: None,
        details,
        date_iso: Some(iso.into()),
        date_is_placeholder: false,
        total: "10.00".into(),
        excluded: false,
    }
}

fn one<'a>(directory: &'a [MerchantStores], key: &str) -> &'a MerchantStores {
    directory
        .iter()
        .find(|m| m.key == key)
        .unwrap_or_else(|| panic!("no merchant {key}"))
}

fn key(number: &str, name: &str) -> StreetKey {
    StreetKey {
        number: number.into(),
        name: name.into(),
    }
}

// ---------------------------------------------------------------------------
// Street keys
// ---------------------------------------------------------------------------

#[test]
fn a_street_is_its_number_and_the_first_words_of_its_name() {
    assert_eq!(
        street_key("120 Maple Grove Road"),
        Some(key("120", "MAPLE GROVE"))
    );
    assert_eq!(
        street_key("120 MAPLE GROVE RD."),
        Some(key("120", "MAPLE GROVE"))
    );
    assert_eq!(street_key("44 Elm St"), Some(key("44", "ELM")));
}

#[test]
fn highway_spellings_and_compass_words_fold_away() {
    let want = Some(key("900", "HWY 12"));
    assert_eq!(street_key("900 HIGHWAY 12 EAST"), want);
    assert_eq!(street_key("900 HWY 12 E"), want);
    assert_eq!(street_key("900 HWY # 12"), want);
    assert_eq!(street_key("900 Highway #12, Unit 4"), want);
}

#[test]
fn the_house_number_is_the_one_before_the_name() {
    // OCR put a stray number in front; a unit label can lead the line too.
    assert_eq!(
        street_key("065 310 Birch Ave, #B"),
        Some(key("310", "BIRCH"))
    );
    assert_eq!(
        street_key("UNIT 310 BIRCH AVENUE"),
        Some(key("310", "BIRCH"))
    );
    assert_eq!(street_key("0310 Birch Ave"), Some(key("310", "BIRCH")));
}

#[test]
fn a_leading_street_type_is_part_of_the_name() {
    assert_eq!(
        street_key("12 ST. JAMES AVENUE EAST"),
        Some(key("12", "ST JAMES"))
    );
}

#[test]
fn a_street_without_a_number_and_a_name_is_no_evidence() {
    assert_eq!(street_key("MAPLE GROVE ROAD"), None);
    assert_eq!(street_key("120"), None);
    assert_eq!(street_key(""), None);
}

#[test]
fn one_ocr_slip_in_a_long_name_is_the_same_street() {
    assert!(same_street(&key("70", "MAPLETON"), &key("70", "HAPLETON")));
    assert!(same_street(&key("70", "MAPLETON"), &key("70", "MAPLET0N")));
    assert!(same_street(&key("70", "MAPLETON"), &key("70", "MAPLETO")));
    // A different house number is a different street, however alike the name.
    assert!(!same_street(&key("70", "MAPLETON"), &key("71", "MAPLETON")));
    // Two edits, or one in a short name, is not a slip.
    assert!(!same_street(&key("70", "MAPLETON"), &key("70", "MAPLEFIN")));
    assert!(!same_street(&key("70", "ELM"), &key("70", "ELK")));
}

// ---------------------------------------------------------------------------
// Evidence
// ---------------------------------------------------------------------------

#[test]
fn store_numbers_lose_their_leading_zeros() {
    let a = evidence(&details(None, None, None, Some("0412")));
    let b = evidence(&details(None, None, None, Some("412")));
    assert_eq!(a, vec![Evidence::Store("412".into())]);
    assert_eq!(a, b);
}

#[test]
fn postal_codes_ignore_spacing_and_us_zips_keep_five_digits() {
    let want = vec![Evidence::Postal("K1A0B1".into())];
    assert_eq!(evidence(&details(None, Some("K1A 0B1"), None, None)), want);
    assert_eq!(evidence(&details(None, Some("k1a-0b1"), None, None)), want);
    assert_eq!(
        evidence(&details(None, Some("12345-6789"), None, None)),
        vec![Evidence::Postal("12345".into())]
    );
    // Not a postal code: no evidence rather than a wrong one.
    assert!(evidence(&details(None, Some("K1A"), None, None)).is_empty());
}

#[test]
fn toll_free_numbers_name_the_chain_not_the_store() {
    assert!(evidence(&details(None, None, Some("1-866-555-0100"), None)).is_empty());
    assert!(evidence(&details(None, None, Some("(800) 555-0100"), None)).is_empty());
    assert_eq!(
        evidence(&details(None, None, Some("1 (613) 555-0100"), None)),
        vec![Evidence::Phone("6135550100".into())]
    );
}

// ---------------------------------------------------------------------------
// The directory
// ---------------------------------------------------------------------------

#[test]
fn a_merchant_is_its_family_else_its_printed_name() {
    assert_eq!(merchant_key("Acme  Foods ", None), "ACME FOODS");
    assert_eq!(
        merchant_key("ACME FOODS(Downtown)", Some("Acme Foods")),
        "ACME FOODS"
    );
    assert_eq!(merchant_key("Acme Foods", Some("  ")), "ACME FOODS");
}

#[test]
fn receipts_sharing_any_evidence_are_one_location() {
    let receipts = vec![
        // street + phone
        visit(
            "a",
            "ACME",
            "2026-01-03",
            details(Some("120 Maple Grove Rd"), None, Some("613-555-0101"), None),
        ),
        // phone only: joins through the phone
        visit(
            "b",
            "ACME",
            "2026-01-02",
            details(None, None, Some("(613) 555-0101"), None),
        ),
        // the street with an OCR slip and a postal code: joins through the street
        visit(
            "c",
            "ACME",
            "2026-01-01",
            details(Some("120 MAPLE GR0VE ROAD"), Some("K1A 0B1"), None, None),
        ),
        // postal only: joins through c's postal code
        visit(
            "d",
            "ACME",
            "2025-12-31",
            details(None, Some("K1A0B1"), None, None),
        ),
    ];
    let directory = store_directory(&receipts);
    let acme = one(&directory, "ACME");
    assert_eq!(acme.locations.len(), 1);
    assert_eq!(acme.locations[0].receipt_ids, ["a", "b", "c", "d"]);
    assert!(acme.unlocated_receipt_ids.is_empty());
}

#[test]
fn different_evidence_is_different_locations() {
    let receipts = vec![
        visit(
            "a",
            "ACME",
            "2026-01-03",
            details(
                Some("120 Maple Grove Rd"),
                Some("K1A 0B1"),
                None,
                Some("12"),
            ),
        ),
        visit(
            "b",
            "ACME",
            "2026-01-02",
            details(Some("8 Harbour St"), Some("K2B 1C2"), None, Some("34")),
        ),
        visit(
            "c",
            "ACME",
            "2026-01-01",
            details(Some("8 HARBOUR STREET"), None, None, None),
        ),
    ];
    let directory = store_directory(&receipts);
    let acme = one(&directory, "ACME");
    let ids: Vec<&[String]> = acme
        .locations
        .iter()
        .map(|l| l.receipt_ids.as_slice())
        .collect();
    assert_eq!(
        ids,
        [
            &["b".to_string(), "c".to_string()][..],
            &["a".to_string()][..]
        ]
    );
}

#[test]
fn a_mall_address_never_joins_two_merchants() {
    let shared = || details(Some("500 Market Square"), Some("K1A 0B1"), None, None);
    let receipts = vec![
        visit("a", "ACME", "2026-01-02", shared()),
        visit("b", "BOLT HARDWARE", "2026-01-01", shared()),
    ];
    let directory = store_directory(&receipts);
    assert_eq!(directory.len(), 2);
    assert_eq!(one(&directory, "ACME").locations[0].receipt_ids, ["a"]);
    assert_eq!(
        one(&directory, "BOLT HARDWARE").locations[0].receipt_ids,
        ["b"]
    );
    assert_ne!(
        one(&directory, "ACME").locations[0].id,
        one(&directory, "BOLT HARDWARE").locations[0].id
    );
}

#[test]
fn a_chain_wide_customer_line_does_not_join_branches() {
    let receipts = vec![
        visit(
            "a",
            "ACME",
            "2026-01-02",
            details(
                Some("120 Maple Grove Rd"),
                None,
                Some("1-877-555-0100"),
                None,
            ),
        ),
        visit(
            "b",
            "ACME",
            "2026-01-01",
            details(Some("8 Harbour St"), None, Some("1-877-555-0100"), None),
        ),
    ];
    assert_eq!(one(&store_directory(&receipts), "ACME").locations.len(), 2);
}

#[test]
fn a_receipt_with_no_evidence_is_its_merchants_but_unlocated() {
    let receipts = vec![
        visit(
            "a",
            "ACME",
            "2026-01-02",
            details(Some("120 Maple Grove Rd"), None, None, None),
        ),
        visit("b", "ACME", "2026-01-01", StoreDetails::default()),
    ];
    let directory = store_directory(&receipts);
    let acme = one(&directory, "ACME");
    assert_eq!(acme.receipt_ids, ["a", "b"]);
    assert_eq!(acme.unlocated_receipt_ids, ["b"]);
    assert_eq!(acme.locations.len(), 1);
}

#[test]
fn a_location_reads_as_its_most_common_details() {
    let receipts = vec![
        visit(
            "a",
            "ACME",
            "2026-01-03",
            details(
                Some("120 MAPLE GR0VE RD"),
                Some("K1A 0B1"),
                None,
                Some("0412"),
            ),
        ),
        visit(
            "b",
            "ACME",
            "2026-01-02",
            details(
                Some("120 Maple Grove Rd"),
                Some("K1A 0B1"),
                None,
                Some("412"),
            ),
        ),
        visit(
            "c",
            "ACME",
            "2026-01-01",
            details(Some("120 Maple Grove Rd"), None, None, None),
        ),
    ];
    let directory = store_directory(&receipts);
    let location = &one(&directory, "ACME").locations[0];
    assert_eq!(
        location.details.street_address.as_deref(),
        Some("120 Maple Grove Rd")
    );
    assert_eq!(location.label, "120 Maple Grove Rd, SPRINGFIELD");
    // Tie between the two readings: the newest wins.
    assert_eq!(location.details.store_number.as_deref(), Some("0412"));
    assert_eq!(location.id, "ACME|S:412");
}

#[test]
fn a_location_without_a_street_is_labelled_by_what_it_has() {
    let receipts = vec![
        visit(
            "a",
            "ACME",
            "2026-01-03",
            details(None, Some("K1A 0B1"), None, Some("0412")),
        ),
        visit(
            "b",
            "BOLT",
            "2026-01-02",
            details(None, Some("K1A 0B1"), Some("613-555-0101"), None),
        ),
        visit(
            "c",
            "CRANE",
            "2026-01-01",
            details(None, None, Some("613-555-0101"), None),
        ),
    ];
    let directory = store_directory(&receipts);
    assert_eq!(one(&directory, "ACME").locations[0].label, "Store #0412");
    assert_eq!(one(&directory, "BOLT").locations[0].label, "K1A 0B1");
    assert_eq!(one(&directory, "CRANE").locations[0].label, "613-555-0101");
}

#[test]
fn visits_are_newest_first_and_undated_ones_last() {
    let mut undated = visit(
        "u",
        "ACME",
        "2026-01-09",
        details(Some("120 Maple Grove Rd"), None, None, None),
    );
    undated.date_is_placeholder = true;
    let receipts = vec![
        undated,
        visit(
            "old",
            "ACME",
            "2025-06-01",
            details(Some("120 Maple Grove Rd"), None, None, None),
        ),
        visit(
            "new",
            "ACME",
            "2026-01-01",
            details(Some("120 Maple Grove Rd"), None, None, None),
        ),
    ];
    let directory = store_directory(&receipts);
    let acme = one(&directory, "ACME");
    assert_eq!(acme.receipt_ids, ["new", "old", "u"]);
    assert_eq!(acme.last_visit, Some(SpendDate::new(2026, 1, 1)));
    assert_eq!(
        acme.locations[0].last_visit,
        Some(SpendDate::new(2026, 1, 1))
    );
}

#[test]
fn spending_leaves_out_excluded_receipts_and_unreadable_totals() {
    let mut excluded = visit(
        "b",
        "ACME",
        "2026-01-02",
        details(Some("120 Maple Grove Rd"), None, None, None),
    );
    excluded.excluded = true;
    let mut unreadable = visit(
        "c",
        "ACME",
        "2026-01-01",
        details(Some("120 Maple Grove Rd"), None, None, None),
    );
    unreadable.total = "N/A".into();
    let mut a = visit(
        "a",
        "ACME",
        "2026-01-03",
        details(Some("120 Maple Grove Rd"), None, None, None),
    );
    a.total = "$12.34".into();
    let directory = store_directory(&[a, excluded, unreadable]);
    let acme = one(&directory, "ACME");
    assert_eq!(acme.spent, 1234);
    assert_eq!(acme.locations[0].spent, 1234);
    assert_eq!(acme.receipt_ids.len(), 3);
}

#[test]
fn merchants_and_locations_are_most_visited_first() {
    let at = |id: &str, merchant: &str, street: &str| {
        visit(
            id,
            merchant,
            "2026-01-01",
            details(Some(street), None, None, None),
        )
    };
    let receipts = vec![
        at("a1", "ACME", "1 One St"),
        at("b1", "BOLT", "1 One St"),
        at("b2", "BOLT", "2 Two St"),
        at("b3", "BOLT", "2 Two St"),
    ];
    let directory = store_directory(&receipts);
    assert_eq!(directory[0].key, "BOLT");
    assert_eq!(directory[0].locations[0].receipt_ids, ["b2", "b3"]);
    assert_eq!(directory[1].key, "ACME");
}

#[test]
fn search_reads_the_merchant_and_every_locations_details() {
    let receipts = vec![visit(
        "a",
        "Acme Foods",
        "2026-01-01",
        details(
            Some("120 Maple Grove Rd"),
            Some("K1A 0B1"),
            None,
            Some("412"),
        ),
    )];
    let directory = store_directory(&receipts);
    let acme = &directory[0];
    for query in ["", "acme", "maple  grove", "springfield", "k1a 0b1", "412"] {
        assert!(matches(acme, query), "{query:?} should match");
    }
    assert!(!matches(acme, "harbour"));
    assert!(location_matches(&acme.locations[0], "maple"));
    assert!(!location_matches(&acme.locations[0], "acme"));
}
