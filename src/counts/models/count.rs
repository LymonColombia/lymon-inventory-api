use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{
    shared::{
        error::DomainError,
        ids::{CountId, ItemId, LocationId, OperationId, TenantId},
        text_enum::text_enum,
        validate,
    },
    stock::models::operation::NewLine,
};

text_enum!(CountStatus {
    Open => "OPEN",
    Posted => "POSTED",
    Cancelled => "CANCELLED",
});

/// A physical count of one location.
#[derive(Debug, Clone)]
pub struct StockCount {
    pub id: CountId,
    pub tenant_id: TenantId,
    pub location_id: LocationId,
    pub status: CountStatus,
    /// Set when posting created adjustments.
    pub operation_id: Option<OperationId>,
    pub counted_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub posted_at: Option<DateTime<Utc>>,
    pub lines: Vec<CountLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountLine {
    pub item_id: ItemId,
    /// Quantity on record when the line was counted. Until then, the quantity
    /// when the count was opened, shown as a hint to the person counting.
    pub expected_qty: Decimal,
    /// `None` until someone counts it.
    pub counted_qty: Option<Decimal>,
}

impl StockCount {
    pub fn open(
        tenant_id: TenantId,
        location_id: LocationId,
        counted_by: Uuid,
        expected: impl IntoIterator<Item = (ItemId, Decimal)>,
    ) -> Self {
        let lines = expected
            .into_iter()
            .map(|(item_id, expected_qty)| CountLine {
                item_id,
                expected_qty,
                counted_qty: None,
            })
            .collect();
        Self {
            id: CountId::new(),
            tenant_id,
            location_id,
            status: CountStatus::Open,
            operation_id: None,
            counted_by,
            created_at: Utc::now(),
            posted_at: None,
            lines,
        }
    }

    /// `on_hand` is the quantity on record for the item right now, read in the
    /// same transaction. It replaces the snapshot taken at opening, so the
    /// difference is measured at the moment of counting: movements before it are
    /// already reflected in what was counted, and movements after it are kept
    /// because posting applies the difference as a delta.
    /// An item that was not expected is added as a new line.
    ///
    /// "Now" is when the line is saved, not when the item was physically
    /// counted: stock moving in between skews the line. This is an accepted
    /// limitation; see `data-model-and-flows.md` §6.4.
    pub fn record(
        &mut self,
        item_id: ItemId,
        counted: Decimal,
        on_hand: Decimal,
    ) -> Result<(), DomainError> {
        self.ensure_open()?;
        let counted = validate::quantity(counted, "Counted quantity")?;
        match self.lines.iter_mut().find(|line| line.item_id == item_id) {
            Some(line) => {
                line.expected_qty = on_hand;
                line.counted_qty = Some(counted);
            }
            None => self.lines.push(CountLine {
                item_id,
                expected_qty: on_hand,
                counted_qty: Some(counted),
            }),
        }
        Ok(())
    }

    /// ADJUSTMENT lines for `counted - on hand at counting`, applied to the stock
    /// as it is when posting. Lines nobody counted are left alone.
    pub fn adjustment_lines(&self) -> Vec<NewLine> {
        self.lines
            .iter()
            .filter_map(|line| {
                let delta = line.counted_qty? - line.expected_qty;
                if delta.is_zero() {
                    return None;
                }
                let increase = delta > Decimal::ZERO;
                Some(NewLine {
                    item_id: line.item_id,
                    quantity: delta.abs(),
                    from_location_id: (!increase).then_some(self.location_id),
                    to_location_id: increase.then_some(self.location_id),
                    unit_cost: None,
                    reason: None,
                })
            })
            .collect()
    }

    /// `operation_id` is `None` when nothing differed.
    pub fn mark_posted(&mut self, operation_id: Option<OperationId>) -> Result<(), DomainError> {
        self.ensure_open()?;
        self.status = CountStatus::Posted;
        self.operation_id = operation_id;
        self.posted_at = Some(Utc::now());
        Ok(())
    }

    pub fn cancel(&mut self) -> Result<(), DomainError> {
        self.ensure_open()?;
        self.status = CountStatus::Cancelled;
        Ok(())
    }

    pub(crate) fn ensure_open(&self) -> Result<(), DomainError> {
        if self.status != CountStatus::Open {
            return Err(DomainError::rule(format!(
                "The count is {}",
                self.status.as_str()
            )));
        }
        Ok(())
    }
}
