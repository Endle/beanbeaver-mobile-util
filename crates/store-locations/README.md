# store-locations

Which store a receipt came from: its merchant, and the branch when the receipt
printed enough of its address to tell. The rules — what counts as one merchant,
what counts as one branch, and how they were measured — are in the crate docs
(`cargo doc -p store-locations --open`), next to the code that applies them.

`spend_store_directory` in `crates/mobile-ffi` is the seam.

## What a screen may claim

| Field | Show | Don't |
|---|---|---|
| `locations` | each branch with its label and visits | a map pin or distance: nothing here is geocoded |
| `label` | as the receipts printed it | a corrected or looked-up address |
| `unlocated_receipt_ids` | "Location unknown", still under the merchant | hide them, or guess a branch |
| `last_visit == None` | "Date unknown" | the scan date |
| `spent` | spending at this merchant or branch, excluded receipts left out | a figure that includes excluded receipts |

## Integrating an app

- **Project, don't pass the record**, like `SpendInput`: id, merchant, family,
  the six detail fields, date, total, excluded.
- **Pass every receipt.** An excluded receipt is still a visit.
- **Cache per store revision**, and filter the cached result for a search
  instead of calling again per keystroke.
- **Location ids are not for storage.** A later receipt that prints a store
  number can change one. Nothing persists them yet; whatever first wants to
  (a user's "this is the same store" link) needs a key that survives that.
- **`price-history` takes the location as input.** Hand each
  `SpendHistoryReceipt` its location id and label from this directory and every
  purchase carries it, with per-location prices under each merchant.
