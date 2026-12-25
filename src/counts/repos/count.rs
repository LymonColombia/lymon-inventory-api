use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    counts::models::count::{CountLine, CountStatus, StockCount},
    shared::{
        ids::{CountId, ItemId, LocationId, OperationId, TenantId},
        pagination::PageRequest,
    },
};

struct CountRow {
    id: Uuid,
    tenant_id: Uuid,
    location_id: Uuid,
    status: String,
    operation_id: Option<Uuid>,
    counted_by: Uuid,
    created_at: DateTime<Utc>,
    posted_at: Option<DateTime<Utc>>,
}

impl CountRow {
    fn into_count(self) -> Result<StockCount, sqlx::Error> {
        Ok(StockCount {
            id: CountId(self.id),
            tenant_id: TenantId(self.tenant_id),
            location_id: LocationId(self.location_id),
            status: CountStatus::parse(&self.status)
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))?,
            operation_id: self.operation_id.map(OperationId),
            counted_by: self.counted_by,
            created_at: self.created_at,
            posted_at: self.posted_at,
            lines: Vec::new(),
        })
    }
}

struct LineRow {
    count_id: Uuid,
    item_id: Uuid,
    expected_qty: Decimal,
    counted_qty: Option<Decimal>,
}

async fn find_count(
    db: &mut PgConnection,
    tenant: TenantId,
    id: CountId,
    for_update: bool,
) -> Result<Option<StockCount>, sqlx::Error> {
    let row = if for_update {
        sqlx::query_as!(
            CountRow,
            "SELECT id, tenant_id, location_id, status, operation_id, counted_by, created_at,
                    posted_at
             FROM stock_counts
             WHERE tenant_id = $1 AND id = $2
             FOR UPDATE",
            tenant.0,
            id.0,
        )
        .fetch_optional(&mut *db)
        .await?
    } else {
        sqlx::query_as!(
            CountRow,
            "SELECT id, tenant_id, location_id, status, operation_id, counted_by, created_at,
                    posted_at
             FROM stock_counts
             WHERE tenant_id = $1 AND id = $2",
            tenant.0,
            id.0,
        )
        .fetch_optional(&mut *db)
        .await?
    };
    let Some(row) = row else {
        return Ok(None);
    };
    let mut count = row.into_count()?;
    count.lines = load_lines(&mut *db, std::slice::from_ref(&id.0))
        .await?
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    Ok(Some(count))
}

pub async fn find(
    db: &mut PgConnection,
    tenant: TenantId,
    id: CountId,
) -> Result<Option<StockCount>, sqlx::Error> {
    find_count(db, tenant, id, false).await
}

pub async fn find_for_update(
    db: &mut PgConnection,
    tenant: TenantId,
    id: CountId,
) -> Result<Option<StockCount>, sqlx::Error> {
    find_count(db, tenant, id, true).await
}

async fn load_lines(
    db: &mut PgConnection,
    count_ids: &[Uuid],
) -> Result<Vec<(Uuid, CountLine)>, sqlx::Error> {
    if count_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query_as!(
        LineRow,
        "SELECT count_id, item_id, expected_qty, counted_qty
         FROM stock_count_lines
         WHERE count_id = ANY($1)
         ORDER BY count_id, item_id",
        count_ids,
    )
    .fetch_all(&mut *db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.count_id,
                CountLine {
                    item_id: ItemId(row.item_id),
                    expected_qty: row.expected_qty,
                    counted_qty: row.counted_qty,
                },
            )
        })
        .collect())
}

#[derive(Debug, Default)]
pub struct CountFilter {
    pub location_id: Option<LocationId>,
    pub status: Option<CountStatus>,
}

pub async fn list(
    db: &mut PgConnection,
    tenant: TenantId,
    reach_ids: Option<Vec<Uuid>>,
    filter: &CountFilter,
    page: PageRequest,
) -> Result<(Vec<StockCount>, u64), sqlx::Error> {
    let rows = sqlx::query_as!(
        CountRow,
        r#"SELECT id, tenant_id, location_id, status, operation_id, counted_by, created_at,
                   posted_at
            FROM stock_counts
            WHERE tenant_id = $1
              AND ($2::uuid IS NULL OR location_id = $2)
              AND ($3::text IS NULL OR status = $3)
              AND ($4::uuid[] IS NULL OR location_id = ANY($4))
            ORDER BY created_at DESC, id
            LIMIT $5 OFFSET $6"#,
        tenant.0,
        filter.location_id.map(|id| id.0),
        filter.status.map(|status| status.as_str()),
        reach_ids.as_deref(),
        page.limit(),
        page.offset(),
    )
    .fetch_all(&mut *db)
    .await?;
    let total: u64 = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
            FROM stock_counts
            WHERE tenant_id = $1
              AND ($2::uuid IS NULL OR location_id = $2)
              AND ($3::text IS NULL OR status = $3)
              AND ($4::uuid[] IS NULL OR location_id = ANY($4))"#,
        tenant.0,
        filter.location_id.map(|id| id.0),
        filter.status.map(|status| status.as_str()),
        reach_ids.as_deref(),
    )
    .fetch_one(&mut *db)
    .await?
    .try_into()
    .map_err(|_| sqlx::Error::InvalidArgument("count does not fit u64".into()))?;
    let mut counts: Vec<StockCount> = rows
        .into_iter()
        .map(CountRow::into_count)
        .collect::<Result<_, _>>()?;
    let ids: Vec<Uuid> = counts.iter().map(|count| count.id.0).collect();
    let lines = load_lines(&mut *db, &ids).await?;
    for (count_id, line) in lines {
        if let Some(count) = counts.iter_mut().find(|count| count.id.0 == count_id) {
            count.lines.push(line);
        }
    }
    Ok((counts, total))
}

pub async fn insert(
    db: &mut PgConnection,
    tenant: TenantId,
    count: &StockCount,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO stock_counts
             (id, tenant_id, location_id, status, operation_id, counted_by,
              created_at, posted_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        count.id.0,
        tenant.0,
        count.location_id.0,
        count.status.as_str(),
        count.operation_id.map(|id| id.0),
        count.counted_by,
        count.created_at,
        count.posted_at,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn insert_lines(
    db: &mut PgConnection,
    tenant: TenantId,
    count_id: CountId,
    lines: &[CountLine],
) -> Result<(), sqlx::Error> {
    for line in lines {
        insert_line(db, tenant, count_id, line).await?;
    }
    Ok(())
}

pub async fn insert_line(
    db: &mut PgConnection,
    tenant: TenantId,
    count_id: CountId,
    line: &CountLine,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO stock_count_lines
             (tenant_id, count_id, item_id, expected_qty, counted_qty)
         VALUES ($1, $2, $3, $4, $5)",
        tenant.0,
        count_id.0,
        line.item_id.0,
        line.expected_qty,
        line.counted_qty,
    )
    .execute(&mut *db)
    .await?;
    Ok(())
}

pub async fn update_line(
    db: &mut PgConnection,
    tenant: TenantId,
    count_id: CountId,
    line: &CountLine,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE stock_count_lines
         SET expected_qty = $3, counted_qty = $4
         WHERE tenant_id = $1 AND count_id = $2 AND item_id = $5",
        tenant.0,
        count_id.0,
        line.expected_qty,
        line.counted_qty,
        line.item_id.0,
    )
    .execute(&mut *db)
    .await?;
    Ok(())
}

pub async fn set_status(
    db: &mut PgConnection,
    tenant: TenantId,
    count: &StockCount,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE stock_counts
         SET status = $2, operation_id = $3, posted_at = $4
         WHERE tenant_id = $1 AND id = $5",
        tenant.0,
        count.status.as_str(),
        count.operation_id.map(|id| id.0),
        count.posted_at,
        count.id.0,
    )
    .execute(&mut *db)
    .await?;
    Ok(())
}
