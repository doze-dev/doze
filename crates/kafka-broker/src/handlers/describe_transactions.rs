//! DescribeTransactions and ListTransactions: what the coordinator knows of its transactional ids, for tooling.

use std::collections::BTreeMap;

use kafka_auth::authz::Operation;
use kafka_meta::TxnState;
use kafka_storage::fs::Fs;
use kafka_wire::ResponseError as E;
use kafka_wire::StrBytes;
use kafka_wire::api::Response;
use kafka_wire::messages::describe_transactions_response::{TopicData, TransactionState};
use kafka_wire::messages::{
    DescribeTransactionsRequest, DescribeTransactionsResponse, ListTransactionsRequest,
    ListTransactionsResponse, ProducerId, TopicName, TransactionalId,
};

use crate::{Broker, Caller, Outcome};

impl<F: Fs> Broker<F> {
    /// Describes each transactional id asked about. One the caller may not DESCRIBE is an entry of 53 and nothing else;
    /// of one it may, the caller is shown the topics it may DESCRIBE.
    pub(crate) async fn describe_transactions(
        &self,
        caller: &Caller,
        req: &DescribeTransactionsRequest,
    ) -> Outcome {
        let guard = self.guard(caller);
        let mut resp = DescribeTransactionsResponse::default();
        for id in &req.transactional_ids {
            if !guard.txn(Operation::Describe, id.0.as_str()) {
                let mut refused = TransactionState::default();
                refused.transactional_id = id.clone();
                refused.error_code = E::TransactionalIdAuthorizationFailed.code();
                resp.transaction_states.push(refused);
                continue;
            }
            let mut s = TransactionState::default();
            s.transactional_id = id.clone();
            s.producer_id = ProducerId(-1);
            s.transaction_start_time_ms = -1;
            match self.txns.get(id.0.as_str()) {
                Some(entry) if entry.read().await.rec.producer_id >= 0 => {
                    let e = entry.read().await;
                    let rec = &e.rec;
                    s.transaction_state = StrBytes::from_static_str(rec.state.name());
                    s.transaction_timeout_ms = rec.timeout_ms;
                    s.producer_id = ProducerId(rec.producer_id);
                    s.producer_epoch = rec.epoch;
                    if rec.state != TxnState::Empty {
                        s.transaction_start_time_ms = rec.started_ms;
                    }
                    let mut by_topic: BTreeMap<&str, Vec<i32>> = BTreeMap::new();
                    for (topic, partition) in &rec.partitions {
                        by_topic.entry(topic.as_str()).or_default().push(*partition);
                    }
                    // A group whose offsets it commits is a partition of the offsets topic, which is written to.
                    for group in &rec.groups {
                        by_topic
                            .entry("__consumer_offsets")
                            .or_default()
                            .push(crate::groups::offsets_partition(group));
                    }
                    s.topics = by_topic
                        .into_iter()
                        .filter(|(topic, _)| guard.topic(Operation::Describe, topic))
                        .map(|(topic, partitions)| {
                            let mut t = TopicData::default();
                            t.topic = TopicName(StrBytes::from_string(topic.to_owned()));
                            t.partitions = partitions;
                            t
                        })
                        .collect();
                }
                _ => {
                    // An id with no transaction is the error and the schema's defaults (producer id 0, no start of -1), as the
                    // recorded Kafka answers (`authz-matrix`, step `alice-describe-transactions`).
                    s = TransactionState::default();
                    s.transactional_id = id.clone();
                    s.error_code = E::TransactionalIdNotFound.code();
                }
            }
            resp.transaction_states.push(s);
        }
        Outcome::Respond(Response::DescribeTransactions(resp))
    }

    /// Lists the transactional ids the caller may DESCRIBE.
    ///
    /// From v2 (KIP-1152) a pattern that is neither null nor empty keeps only the ids it matches whole (Java's
    /// `Matcher.matches`); one that does not compile is INVALID_REGULAR_EXPRESSION (128) for the whole request, with no
    /// rows (`TransactionStateManager.listTransactionStates`). The pattern is read by `regex-lite`, not Java's `Pattern`:
    /// the syntax they share is the same, and what only Java has (look-around, back-references, possessive quantifiers) is
    /// refused here as not compiling.
    pub(crate) async fn list_transactions(
        &self,
        caller: &Caller,
        req: &ListTransactionsRequest,
    ) -> Outcome {
        use kafka_wire::messages::list_transactions_response::TransactionState as Listed;
        let guard = self.guard(caller);
        let mut resp = ListTransactionsResponse::default();
        let pattern = match req
            .transactional_id_pattern
            .as_deref()
            .filter(|p| !p.is_empty())
        {
            None => None,
            Some(text) => match regex_lite::Regex::new(&format!("^(?:{text})$")) {
                Ok(compiled) => Some(compiled),
                Err(_) => {
                    resp.error_code = E::InvalidRegularExpression.code();
                    return Outcome::Respond(Response::ListTransactions(resp));
                }
            },
        };
        let mut rows: Vec<Listed> = Vec::new();
        for entry in self.txns.all() {
            let e = entry.read().await;
            let state = e.rec.state.name();
            let wanted_state = req.state_filters.is_empty()
                || req.state_filters.iter().any(|f| f.as_str() == state);
            let wanted_producer = req.producer_id_filters.is_empty()
                || req
                    .producer_id_filters
                    .iter()
                    .any(|p| p.0 == e.rec.producer_id);
            // (Only an id that has no transaction at all, one just made ready, is begun at -1 in Kafka; a finished transaction
            // keeps the time it began.)
            let began = if e.rec.state != TxnState::Empty {
                e.rec.started_ms
            } else {
                -1
            };
            let long_enough = req.duration_filter < 0
                || crate::clock::now().get().saturating_sub(began) > req.duration_filter;
            if !guard.txn(Operation::Describe, &e.rec.id) {
                continue;
            }
            if e.rec.producer_id < 0 || !wanted_state || !wanted_producer || !long_enough {
                continue;
            }
            if pattern.as_ref().is_some_and(|p| !p.is_match(&e.rec.id)) {
                continue;
            }
            let mut row = Listed::default();
            row.transactional_id = TransactionalId(StrBytes::from_string(e.rec.id.clone()));
            row.producer_id = ProducerId(e.rec.producer_id);
            row.transaction_state = StrBytes::from_static_str(state);
            rows.push(row);
        }
        rows.sort_by(|a, b| {
            a.transactional_id
                .0
                .as_str()
                .cmp(b.transactional_id.0.as_str())
        });
        resp.transaction_states = rows;
        Outcome::Respond(Response::ListTransactions(resp))
    }
}
