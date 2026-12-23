//! Paging shared by the two order lists: how big a page is, and how "is
//! there another page" is decided.

use kudicall_domain::commerce::{OrderCursor, OrderSummary};

/// Rows per page when the caller doesn't say.
pub const DEFAULT_ORDER_PAGE_SIZE: u32 = 30;
/// The most rows a caller may ask for in one page.
pub const MAX_ORDER_PAGE_SIZE: u32 = 50;

/// One page of an order list and where the next one starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderSummaryPage {
    /// The rows, newest first.
    pub orders: Vec<OrderSummary>,
    /// Pass this as `after` to get the next page. `None` on the last page.
    pub next_cursor: Option<OrderCursor>,
}

/// The page size to use: the request's, clamped into `1..=MAX`, else the default.
pub fn page_size(requested: Option<u32>) -> u32 {
    requested
        .unwrap_or(DEFAULT_ORDER_PAGE_SIZE)
        .clamp(1, MAX_ORDER_PAGE_SIZE)
}

/// Turns `size + 1` fetched rows into a page. Asking the repository for one row
/// more than the page holds is how "is there a next page" is known without a
/// count query: if the extra row exists there is a next page, and the cursor
/// is the last row that is kept.
pub fn into_page(mut rows: Vec<OrderSummary>, size: u32) -> OrderSummaryPage {
    let size = size as usize;
    let has_next = rows.len() > size;
    rows.truncate(size);
    let next_cursor = if has_next {
        rows.last().map(OrderSummary::cursor)
    } else {
        None
    };
    OrderSummaryPage {
        orders: rows,
        next_cursor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_size_defaults_and_clamps() {
        assert_eq!(page_size(None), DEFAULT_ORDER_PAGE_SIZE);
        assert_eq!(page_size(Some(0)), 1);
        assert_eq!(page_size(Some(7)), 7);
        assert_eq!(page_size(Some(10_000)), MAX_ORDER_PAGE_SIZE);
    }
}
