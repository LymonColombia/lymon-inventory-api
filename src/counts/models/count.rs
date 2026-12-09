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
    /// Quantity on record when the count was opened.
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

    /// An item that was not expected is added with `expected_qty` 0.
    pub fn record(&mut self, item_id: ItemId, counted: Decimal) -> Result<(), DomainError> {
        self.ensure_open()?;
        let counted = validate::quantity(counted, "Counted quantity")?;
        match self.lines.iter_mut().find(|line| line.item_id == item_id) {
            Some(line) => line.counted_qty = Some(counted),
            None => self.lines.push(CountLine {
                item_id,
                expected_qty: Decimal::ZERO,
                counted_qty: Some(counted),
            }),
        }
        Ok(())
    }

    /// ADJUSTMENT lines for the differences. Lines nobody counted are left alone.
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

    fn ensure_open(&self) -> Result<(), DomainError> {
        if self.status != CountStatus::Open {
            return Err(DomainError::rule(format!(
                "The count is {}",
                self.status.as_str()
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences_become_one_sided_lines() {
        let (towel, soap, remote) = (ItemId::new(), ItemId::new(), ItemId::new());
        let room = LocationId::new();
        let expected = [(towel, Decimal::from(2)), (remote, Decimal::ONE)];
        let mut count = StockCount::open(TenantId::new(), room, Uuid::now_v7(), expected);
        count.record(towel, Decimal::ONE).unwrap();
        count.record(soap, Decimal::from(3)).unwrap();

        let lines = count.adjustment_lines();
        assert_eq!(lines.len(), 2); // the remote was not counted
        assert_eq!(
            (lines[0].from_location_id, lines[0].to_location_id),
            (Some(room), None)
        );
        assert_eq!(
            (lines[1].from_location_id, lines[1].to_location_id),
            (None, Some(room))
        );
    }

    #[test]
    fn a_posted_count_cannot_change() {
        let mut count = StockCount::open(TenantId::new(), LocationId::new(), Uuid::now_v7(), []);
        count.mark_posted(None).unwrap();
        assert!(count.record(ItemId::new(), Decimal::ONE).is_err());
        assert!(count.cancel().is_err());
    }
}
