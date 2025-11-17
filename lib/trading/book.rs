use ordered_float::OrderedFloat;
use tokio_tungstenite::tungstenite::http::request;

use crate::trading::{CurrentHoldingPerPrice, MatchedOrders, OrderStatus};

use super::{Instrument, Order, PriceColumns, TradeRequest};
use crate::utils::{add_each, get_timestamp_ms, match_at_price_level};
use crossbeam::atomic::AtomicCell;
use dashmap::DashMap;
use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::vec;

pub struct MutableWrapper<T: std::fmt::Debug>(AtomicCell<T>);

//  Table columns ->  HashMap<asset (BTC-USD), { asks,bids, spread,orders }>
pub type OrderTable = DashMap<Instrument, PriceColumns>;

#[derive(Debug, Clone)]
pub struct OrderBook<'a> {
    pub exchange: &'a str,
    pub asset_order_table: Arc<OrderTable>,
}

impl<'a> OrderBook<'a> {
    pub fn show(&self) {
        // create a table with popular library here using to display PriceColums here
    }

    pub fn new(exchange_name: &'a str) -> Self {
        Self {
            exchange: exchange_name,
            asset_order_table: Arc::default(),
        }
    }

    pub fn add_asset(&self, name: Instrument) {
        if !self.asset_order_table.contains_key(&name) {
            self.asset_order_table.entry(name).or_default();
        }
    }

    pub fn add_order(&self, mut order: Order, asset: &Instrument) {
        if let Some(mut table) = self.asset_order_table.get_mut(asset) {
            add_each(&mut table, &mut order);
            table.orders.push_back(order);

            table.update_spread_and_mid_price();
        }
    }

    pub fn get_name(&self) -> String {
        self.exchange.to_owned()
    }
}

// -----------------ORDER_MATCHING LOGIC--------------------------------------------------------- //

impl<'a> OrderBook<'a> {
    pub async fn match_orders(&self, external_collection: Arc<OrderBook<'a>>) {
        // extend our assert_table with the other another one from a different exchange

        for mut external_table in external_collection.asset_order_table.iter_mut() {
            let (assets, extern_asset_table) = external_table.pair_mut();

            if let (Some(mut asset_table)) = self.asset_order_table.get_mut(assets) {
                use TradeRequest::*;
                let mut orders_to_remove = Vec::new();
                let mut orders_to_update = Vec::new();
                let mut history_to_add = Vec::new();

                for order in asset_table.orders.iter_mut() {
                    let mut remaining_qty = order.quantity;
                    let price: OrderedFloat<f32> = order.price.into();
                    if order.remaining_qty > 0 {
                        remaining_qty = order.remaining_qty;
                    }
                    match order.request {
                        Ask => {
                            let mut bids = extern_asset_table.bids.iter_mut();

                            if let Some((mut x, holding)) = bids.next_back() {
                                while price <= *x {
                                    let (matched_qty, remove) =
                                        match_at_price_level(holding, &mut remaining_qty);

                                    orders_to_remove.extend(remove);

                                    holding.update_qty_and_amount();
                                    if matched_qty > 0 {
                                        let matched_order =
                                            MatchedOrders::new(**x, matched_qty, "external");
                                        order.filled_with.push_back(matched_order);
                                    }
                                    if let Some((a, _)) = bids.next_back() {
                                        x = a;
                                    } else {
                                        break;
                                    }
                                }
                            }
                        }
                        Bid => {
                            let mut asks = extern_asset_table.asks.iter_mut();

                            if let Some((mut x, holding)) = asks.next() {
                                while price >= *x {
                                    let (matched_qty, remove) =
                                        match_at_price_level(holding, &mut remaining_qty);
                                    holding.update_qty_and_amount();
                                    if matched_qty > 0 {
                                        let matched_order =
                                            MatchedOrders::new(**x, matched_qty, "external");
                                        order.filled_with.push_back(matched_order);
                                    }
                                    if let Some((a, _)) = asks.next() {
                                        x = a;
                                    } else {
                                        break;
                                    }
                                }
                            }
                        }
                    }

                    let acc_qty = order.filled_with.iter().fold(0, |c, n| c + n.quantity);
                    // to get an arbitrage, if our price column is extended with another column from a different exchange and some of our trades are filled with other

                    if remaining_qty != 0 && remaining_qty < order.quantity {
                        order.status = OrderStatus::Partial;
                        order.remaining_qty = order.quantity - acc_qty;
                        println!(
                            "{:#?}  partially completed with the following trade matches {:#?}",
                            order, order.filled_with
                        );
                        orders_to_update.push(order.clone());
                    }
                    if remaining_qty == 0
                        && !order.filled_with.is_empty()
                        && acc_qty == order.quantity
                    {
                        // marked as completed
                        order.status = OrderStatus::Completed;
                        if order.is_arbitrage {
                            println!(" arbitrage detectd")
                        }

                        println!(
                            "{:#?}  Completed with the following trade matches {:#?}",
                            order, order.filled_with
                        );
                        // remove the existing value in place
                        let completed = std::mem::take(order);
                        history_to_add.push(completed);
                    }
                }

                for order_to_remove in orders_to_remove {
                    asset_table.orders.retain(|o| o.id != order_to_remove)
                }

                for order in orders_to_update {
                    if let Some(existing_order) =
                        asset_table.orders.iter_mut().find(|o| o.id == order.id)
                    {
                        *existing_order = order;
                    }
                }

                asset_table.history.extend(history_to_add);

                asset_table.update_spread_and_mid_price();
                // remove all used items
                asset_table
                    .bids
                    .retain(|_, holding| holding.total_quantity != 0);
                asset_table
                    .asks
                    .retain(|_, holding| holding.total_quantity != 0);

                asset_table.orders.retain(|ord| ord.quantity > 0)
            }
        }
    }
}
