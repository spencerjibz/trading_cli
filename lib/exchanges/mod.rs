mod okex;
use anyhow::anyhow;
use dashmap::DashMap;
use futures_util::{stream::FuturesUnordered, task::FutureObj, StreamExt};
use itertools::Itertools;
pub use okex::*;
use reqwest::Client;
mod deribit;
use crate::{exchanges, trading::Instrument};
pub use deribit::*;
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt::Debug, ptr::read, sync::Arc};

use tokio_tungstenite::tungstenite::http::response;
#[derive(Clone, Copy)]
pub enum ExchangeType {
    Deribit,
    Okex,
}
#[derive(Serialize)]
/// exchange settings to use for connnections
pub enum Exchanges<'a> {
    // (name,url, initial_message)
    Deribit(&'a str, &'a str, DeribitInitMessage),
    Okex(&'a str, &'a str, OkexInitMessage),
}

impl<'a> Exchanges<'a> {
    pub fn exchange_type(&self) -> ExchangeType {
        match self {
            Exchanges::Deribit(_, _, deribit_init_message) => ExchangeType::Deribit,
            Exchanges::Okex(_, _, okex_init_message) => ExchangeType::Okex,
        }
    }
    pub fn init_message(&mut self) -> &mut dyn MessageExtendable {
        match self {
            Exchanges::Deribit(_, _, response) => response as &mut dyn MessageExtendable,
            Exchanges::Okex(_, _, response) => response as &mut dyn MessageExtendable,
        }
    }
    pub fn get_url(&self) -> &'a str {
        match &self {
            Exchanges::Deribit(_, url, _) => url,
            Exchanges::Okex(_, url, _) => url,
        }
    }

    pub fn heart_beat(&self) -> anyhow::Result<String> {
        match self {
            Exchanges::Deribit(_, _, deribit_message) => {
                let deribit_message = DeribitHeartBeat::default();
                deribit_message.to_json()
            }
            Exchanges::Okex(_, _, okex_init_message) => OkexHeartBeat::Ping.to_json(),
        }
    }
    pub fn get_name(&self) -> &'a str {
        match &self {
            Exchanges::Deribit(name, _, _) => name,
            Exchanges::Okex(name, _, _) => name,
        }
    }

    pub async fn get_instruments(&self, ccy_pairs: Vec<&str>) -> anyhow::Result<Vec<Instrument>> {
        use std::future::Future;
        let client = Client::new();
        let mut results = vec![];
        let mut params = vec![];
        let mut url = "https://www.deribit.com/api/v2/public/get_instruments";
        match self {
            Exchanges::Deribit(_, _, deribit_init_message) => {
                params = ccy_pairs
                    .into_iter()
                    .map(|pair| {
                        [
                            ("currency", pair.split('-').nth(0).unwrap_or_default()),
                            ("kind", "option"),
                            ("expired", "false"),
                        ]
                    })
                    .collect_vec();
            }
            Exchanges::Okex(_, _, okex_init_message) => {
                url = "https://okx.com/api/v5/public/instruments";
                params = ccy_pairs
                    .into_iter()
                    .map(|pair| [("instFamily", pair), ("instType", "OPTION"), ("", "")])
                    .collect_vec();
            }
        }

        let mut tasks: FuturesUnordered<_> = params
            .into_iter()
            .map(|param| {
                let value = client.clone();
                async move {
                    let resp = value.get(url).query(&param).send().await?;
                    let result: InstrumentsResponse = resp.json().await?;
                    Ok::<InstrumentsResponse, anyhow::Error>(result)
                }
            })
            .collect();

        while let Some(resp) = tasks.next().await {
            let result = resp?.get_instruments();
            results.extend(result);
        }

        Ok(results)
    }
}

/// ask-bid pairs in the form of a tuple of (asks, bids)
type AskBidPairs = (Vec<(f32, f32)>, Vec<(f32, f32)>);

/// make return values easier to use, we only care about the bids, asks and instrument name fields
/// This gives us one unified interface for each exchange's response to use
pub trait Returnable {
    fn asks_bids_pair(&self) -> Option<AskBidPairs>;
    fn instrument_name(&self) -> Option<Instrument>;
}

pub trait MessageExtendable: Debug {
    fn add_asset(&mut self, asset: &str);
    fn to_json(&self) -> anyhow::Result<String>;
}
/// For global usage;
lazy_static! {
    pub static ref EXCHANGES: DashMap<&'static str, Exchanges<'static>> = {
        let mut map = DashMap::new();
        let deribit_message = DeribitInitMessage::default();
        let deribit_name = "deribit";
        let okex_name = "okex";
        let okex_message = OkexInitMessage::default();
        let okex_url = "wss://ws.okx.com:8443/ws/v5/public";
        let deribit_url = "wss://www.deribit.com/ws/api/v2";
        map.insert(
            deribit_name,
            Exchanges::Deribit(deribit_name, deribit_url, deribit_message),
        );
        map.insert(
            okex_name,
            Exchanges::Okex(okex_name, okex_url, okex_message),
        );

        map
    };
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(untagged)]
pub enum InstrumentsResponse {
    Deribit {
        result: Vec<DeribitInstrumentResponse>,
    },
    Okex {
        data: Vec<OkexInstrumentResponse>,
    },
}

impl InstrumentsResponse {
    pub fn get_instruments(&self) -> Vec<Instrument> {
        match self {
            InstrumentsResponse::Deribit { result } => result
                .iter()
                .filter_map(|response| response.get_instrument())
                .collect(),
            InstrumentsResponse::Okex { data } => data
                .iter()
                .filter_map(|response| response.get_instrument())
                .collect(),
        }
    }
}
