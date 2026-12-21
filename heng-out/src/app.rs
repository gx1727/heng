// 由 hengc 自动生成，请勿手工修改。
#![allow(dead_code, unused_variables, unused_mut)]

pub type Qty = i64;
pub const QTY_MIN: i64 = 0;

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub struct SkuId(pub u64);
impl SkuId {
    pub fn new(v: u64) -> Self { Self(v) }
    pub fn get(&self) -> u64 { self.0 }
}
// 关联实体: Sku

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub struct OrderId(pub u64);
impl OrderId {
    pub fn new(v: u64) -> Self { Self(v) }
    pub fn get(&self) -> u64 { self.0 }
}
// 关联实体: Order

pub type Quantity = i64;
pub const QUANTITY_MIN: i64 = 0;

pub type StockQty = i64;
pub const STOCKQTY_MIN: i64 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservationStatus {
    Pending,
    Reserved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservationStatus {
    Pending,
    Reserved,
    Released,
    Consumed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkuRow {
    pub id: SkuId,
    pub available_qty: StockQty,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderRow {
    pub id: OrderId,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StockReservationRow {
    pub order_id: OrderId,
    pub sku_id: SkuId,
    pub qty: Quantity,
    pub status: i64,
    pub version: i64,
}


pub fn print_api() {
    println!("=== Heng API 目录 ===");
    println!("  type Qty");
    println!("  type SkuId");
    println!("  type OrderId");
    println!("  type Quantity");
    println!("  type StockQty");
    println!("  state ReservationStatus {{ Pending, Reserved }}");
    println!("  state ReservationStatus {{ Pending, Reserved, Released, Consumed }}");
    println!("  schema Sku {{ id: SkuId, available_qty: StockQty, version: Int }}");
    println!("  schema Order {{ id: OrderId, version: Int }}");
    println!("  schema StockReservation {{ order_id: OrderId, sku_id: SkuId, qty: Quantity, status: ReservationStatus, version: Int }}");
    println!("  rule BadTransition()");
    println!("  rule UndeclaredWrite()");
    println!("  rule UnsafeExit()");
    println!("  rule ImpossiblePrecondition(qty: Qty)");
    println!("  rule MissingAfterContract()");
    println!("  rule ReserveStock(sku_id: SkuId, order_id: OrderId, qty: Quantity)");
}
