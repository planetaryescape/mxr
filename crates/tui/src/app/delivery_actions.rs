use super::App;
use mxr_client::types::DeliveryData;
use mxr_client::{ops, Command};
use mxr_core::MxrError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedDelivery {
    pub id: mxr_core::DeliveryId,
    pub at: usize,
}

#[derive(Debug, Clone)]
pub struct DeliveryChange {
    pub request: Command,
    pub done: String,
    pub closed: ClosedDelivery,
    pub turn: u64,
}

impl App {
    pub(super) fn resolve_selected_delivery(&mut self) {
        let Some(row) = self.deliveries.selected_row() else {
            return;
        };
        if row.delivered_at.is_some() {
            self.status_message = Some("Already delivered".into());
            return;
        }
        let id = row.id.clone();
        self.close_delivery(
            id.clone(),
            Command::ResolveDelivery(ops::ResolveDelivery { delivery_id: id }),
            "Marked delivered",
        );
    }

    pub(super) fn dismiss_selected_delivery(&mut self) {
        let Some(id) = self.deliveries.selected_row().map(|row| row.id.clone()) else {
            return;
        };
        self.close_delivery(
            id.clone(),
            Command::DismissDelivery(ops::DismissDelivery { delivery_id: id }),
            "Dismissed",
        );
    }

    fn close_delivery(&mut self, id: mxr_core::DeliveryId, change: Command, done: &str) {
        let closed = ClosedDelivery {
            id,
            at: self.deliveries.selected,
        };
        self.deliveries.closed = Some(closed.clone());
        self.queue_delivery_change(change, format!("{done}. u undoes it"), closed);
    }

    fn queue_delivery_change(&mut self, request: Command, done: String, closed: ClosedDelivery) {
        self.deliveries.turn += 1;
        self.pending_delivery_change = Some(DeliveryChange {
            request,
            done,
            closed,
            turn: self.deliveries.turn,
        });
    }

    pub(super) fn reopen_closed_delivery(&mut self) {
        let Some(closed) = self.deliveries.closed.take() else {
            self.status_message = Some("Nothing to undo on this page".into());
            return;
        };
        self.deliveries.selected = closed.at;
        let request = Command::ReopenDelivery(ops::ReopenDelivery {
            delivery_id: closed.id.clone(),
        });
        self.queue_delivery_change(request, "Put back".into(), closed);
    }

    pub(crate) fn delivery_changed(
        &mut self,
        change: DeliveryChange,
        changed: Result<(), MxrError>,
        rows: Result<Vec<DeliveryData>, MxrError>,
    ) {
        let newest = change.turn == self.deliveries.turn;
        if !newest && changed.is_ok() {
            return;
        }
        match rows {
            _ if !newest => {}
            Ok(rows) => self.deliveries.set_rows(rows),
            Err(error) => self.deliveries.set_error(error.to_string()),
        }
        if changed.is_ok()
            && matches!(
                change.request,
                Command::ReopenDelivery(ops::ReopenDelivery { .. })
            )
        {
            if let Some(at) = self
                .deliveries
                .rows
                .iter()
                .position(|row| row.id == change.closed.id)
            {
                self.deliveries.selected = at;
            }
        }
        self.status_message = Some(match changed {
            Ok(()) => change.done,
            Err(error) => {
                if newest
                    && matches!(
                        change.request,
                        Command::ReopenDelivery(ops::ReopenDelivery { .. })
                    )
                {
                    self.deliveries.closed.get_or_insert(change.closed);
                } else if newest && self.deliveries.closed.as_ref() == Some(&change.closed) {
                    self.deliveries.closed = None;
                }
                format!("Could not change the delivery: {error}")
            }
        });
    }
}
