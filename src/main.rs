use color_eyre::eyre;

use lib::{
    exchanges::{DeribitResponse, OkexResponse},
    trading::OrderBook,
    ui::app::*,
    utils::{create_connection, fetch_bids_and_asks, ReaderStream},
};
use std::sync::Arc;

use tokio_util::sync::CancellationToken;
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    console_subscriber::init();
    init_error_hooks()?;
    let cancel: Arc<CancellationToken> = std::sync::Arc::default();
    let deribit_order_book = Arc::new(OrderBook::new("deribit"));
    let okex_order_book = Arc::new(OrderBook::new("okex"));
    let pairs = vec!["BTC-USD"];
    let (mut deribit_reader, _msgs, _deribit_heartbeart) =
        create_connection("deribit", cancel.clone(), &pairs).await?;

    let mut app = App::new(
        (
            deribit_order_book.asset_order_table.clone(),
            okex_order_book.asset_order_table.clone(),
        ),
        cancel.clone(),
    );
    let (mut okex_reader, _msgs, _okex_heatbeat) =
        create_connection("okex", cancel.clone(), &pairs).await?;
    let cancel_token = cancel.clone();

    // run the UI in the separate thread
    tokio::task::spawn_blocking(move || {
        let mut terminal = init_terminal()?;
        app.run(&mut terminal)?;
        restore_terminal()?;
        Ok::<(), eyre::Error>(())
    });

    let _ = handle_trading(
        &mut okex_reader,
        &mut deribit_reader,
        cancel_token,
        (deribit_order_book, okex_order_book),
    )
    .await;
    Ok(())
}
type StreamReader = ReaderStream;
type OrderBookCollection<'a> = Arc<OrderBook<'a>>;
type OrderBooksCollections<'a> = (OrderBookCollection<'a>, OrderBookCollection<'a>);

async fn handle_trading(
    okex_reader: &mut StreamReader,
    deribit_reader: &mut StreamReader,
    cancel_token: Arc<CancellationToken>,
    order_books_cols: OrderBooksCollections<'_>,
) -> anyhow::Result<()> {
    while !cancel_token.is_cancelled() {
        let (deribit_order_book, okex_order_book) = order_books_cols.clone();

        let task = fetch_bids_and_asks::<OkexResponse>(okex_reader, okex_order_book.clone());
        let task_o =
            fetch_bids_and_asks::<DeribitResponse>(deribit_reader, deribit_order_book.clone());

        tokio::select! {
               Ok(msgs) = task_o => {
                 add_logs(msgs);
             deribit_order_book.match_orders(okex_order_book.clone()).await;
              }

               Ok(queues) =  task => {
                    add_logs(queues);
                  okex_order_book.match_orders(deribit_order_book.clone()).await;

              }

        }
    }
    Ok(())
}
