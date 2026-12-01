use super::App;
use mxr_core::MxrError;
use mxr_protocol::{DeliveryData, Request};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedDelivery {
    pub id: mxr_core::DeliveryId,
    pub at: usize,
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
            Request::ResolveDelivery { delivery_id: id },
            "Marked delivered",
        );
    }

    pub(super) fn dismiss_selected_delivery(&mut self) {
        let Some(id) = self.deliveries.selected_row().map(|row| row.id.clone()) else {
            return;
        };
        self.close_delivery(
            id.clone(),
            Request::DismissDelivery { delivery_id: id },
            "Dismissed",
        );
    }

    fn close_delivery(&mut self, id: mxr_core::DeliveryId, change: Request, done: &str) {
        self.deliveries.closed = Some(ClosedDelivery {
            id,
            at: self.deliveries.selected,
        });
        self.pending_delivery_change = Some((change, format!("{done}. u undoes it")));
    }

    pub(super) fn reopen_closed_delivery(&mut self) {
        let Some(closed) = self.deliveries.closed.take() else {
            self.status_message = Some("Nothing to undo on this page".into());
            return;
        };
        self.deliveries.selected = closed.at;
        self.pending_delivery_change = Some((
            Request::ReopenDelivery {
                delivery_id: closed.id,
            },
            "Put back".into(),
        ));
    }

    pub(crate) fn delivery_changed(
        &mut self,
        changed: Result<String, MxrError>,
        rows: Result<Vec<DeliveryData>, MxrError>,
    ) {
        match rows {
            Ok(rows) => self.deliveries.set_rows(rows),
            Err(error) => self.deliveries.set_error(error.to_string()),
        }
        self.status_message = Some(match changed {
            Ok(done) => done,
            Err(error) => {
                self.deliveries.closed = None;
                format!("Could not change the delivery: {error}")
            }
        });
    }
}
