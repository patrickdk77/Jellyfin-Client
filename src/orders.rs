//! Orders for the server, like "Remove from collection" or "Restart server".

/// The last order that is on its way. The next one of the same page and account waits for it, because it can depend on
/// what that has done.
pub(super) struct Orders<P>(Option<(P, flume::Receiver<()>)>);

impl<P> Default for Orders<P> {
    fn default() -> Self {
        Self(None)
    }
}

impl<P: PartialEq> Orders<P> {
    /// Sends an order of `place`, whatever the page does meanwhile and even if nobody waits for the answer.
    pub(super) fn send<T: Send + 'static>(
        &mut self,
        place: P,
        order: impl FnOnce() -> T + Send + 'static,
    ) -> flume::Receiver<T> {
        let (is_on_its_way, end) = flume::bounded(0);
        let last = self.0.take().filter(|(other, _)| *other == place);
        let last = last.map(|(_, last)| last);
        self.0 = Some((place, end));
        let (tx, answer) = flume::bounded(1);
        std::thread::spawn(move || {
            if let Some(last) = last {
                // Nothing is ever sent. It returns when the thread of that order has ended.
                let _ = last.recv();
            }
            let _ = tx.send(order());
            drop(is_on_its_way);
        });
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::Orders;
    use std::time::Duration;

    #[test]
    fn no_order_is_lost_and_they_keep_their_order() {
        let mut orders = Orders::default();
        let (tx, done) = flume::unbounded();
        let (go, wait) = flume::bounded::<()>(0);
        let send = |orders: &mut Orders<&str>, name: &'static str| {
            let (tx, wait) = (tx.clone(), wait.clone());
            orders.send("backups", move || {
                if name == "first" {
                    let _ = wait.recv();
                }
                tx.send(name).unwrap();
                name
            })
        };
        // The page of the first one is gone, so nobody waits for its answer.
        drop(send(&mut orders, "first"));
        let second = send(&mut orders, "second");
        // The third one fails. The next one still goes.
        let third = orders.send("backups", || panic!("this order fails"));
        let fourth = send(&mut orders, "fourth");
        assert!(fourth.recv_timeout(Duration::from_millis(100)).is_err() && done.is_empty());
        drop(go);
        assert_eq!(fourth.recv(), Ok("fourth"));
        assert_eq!(
            (second.recv(), third.recv()),
            (Ok("second"), Err::<(), _>(flume::RecvError::Disconnected))
        );
        assert_eq!(done.drain().collect::<Vec<_>>(), ["first", "second", "fourth"]);
    }

    #[test]
    fn an_order_of_another_page_does_not_wait() {
        let mut orders = Orders::default();
        let (go, wait) = flume::bounded::<()>(0);
        let backup = orders.send("backups", move || wait.recv().is_err());
        assert_eq!(
            orders.send("collection", || 1).recv_timeout(Duration::from_secs(20)),
            Ok(1)
        );
        assert!(backup.is_empty());
        drop(go);
        assert_eq!(backup.recv(), Ok(true));
    }
}
