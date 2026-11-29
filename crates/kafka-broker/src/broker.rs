//! The broker: one decoded request in, one outcome out.

use std::sync::Arc;

use kafka_meta::{FileMode, MetaStore};
use kafka_storage::Trust;
use kafka_storage::fs::{Fs, RealFs};
use kafka_storage::marker::{StopState, record_clean_stop};
use kafka_wire::messages::ApiKey;
use kafka_wire::profile::ApiSet;

use crate::authorizer::Authorizer;
use crate::groups::{ConsumerConfig, Groups, Settings, member_ids};
use crate::partitions::Partitions;
use crate::{BrokerError, Config, blocking};

mod dispatch;
mod served;

pub use served::Served;

/// The APIs this broker has a handler for. ApiVersions advertises exactly these (and only those the Kafka
/// version being stood for offers), and a request for any other is not accepted. A phase adds the APIs it
/// serves here and a handler for each in [`Broker::handle`]; the `match` there has no wildcard, so a new API
/// that is neither handled nor listed as unserved does not compile.
const SERVED: &[ApiKey] = &[
    ApiKey::ApiVersions,
    ApiKey::Metadata,
    ApiKey::CreateTopics,
    ApiKey::DeleteTopics,
    ApiKey::Produce,
    ApiKey::InitProducerId,
    ApiKey::Fetch,
    ApiKey::ListOffsets,
    ApiKey::FindCoordinator,
    ApiKey::JoinGroup,
    ApiKey::SyncGroup,
    ApiKey::Heartbeat,
    ApiKey::LeaveGroup,
    ApiKey::OffsetCommit,
    ApiKey::OffsetFetch,
    ApiKey::OffsetDelete,
    ApiKey::DescribeGroups,
    ApiKey::ListGroups,
    ApiKey::DeleteGroups,
    ApiKey::ConsumerGroupHeartbeat,
    ApiKey::ConsumerGroupDescribe,
    ApiKey::DeleteRecords,
    ApiKey::CreatePartitions,
    ApiKey::DescribeConfigs,
    ApiKey::AlterConfigs,
    ApiKey::IncrementalAlterConfigs,
    ApiKey::DescribeCluster,
    ApiKey::DescribeProducers,
    ApiKey::AddPartitionsToTxn,
    ApiKey::AddOffsetsToTxn,
    ApiKey::EndTxn,
    ApiKey::TxnOffsetCommit,
    ApiKey::DescribeTransactions,
    ApiKey::ListTransactions,
    ApiKey::DescribeAcls,
    ApiKey::CreateAcls,
    ApiKey::DeleteAcls,
    ApiKey::DescribeUserScramCredentials,
    ApiKey::AlterUserScramCredentials,
    ApiKey::ShareGroupHeartbeat,
    ApiKey::ShareGroupDescribe,
    ApiKey::ShareFetch,
    ApiKey::ShareAcknowledge,
    ApiKey::DescribeShareGroupOffsets,
    ApiKey::AlterShareGroupOffsets,
    ApiKey::DeleteShareGroupOffsets,
    ApiKey::OffsetForLeaderEpoch,
    ApiKey::DescribeLogDirs,
    ApiKey::DescribeClientQuotas,
    ApiKey::AlterClientQuotas,
    ApiKey::StreamsGroupHeartbeat,
    ApiKey::StreamsGroupDescribe,
    ApiKey::StreamsGroupTopologyDescriptionUpdate,
    ApiKey::DescribeTopicPartitions,
    ApiKey::ElectLeaders,
    ApiKey::AlterPartitionReassignments,
    ApiKey::ListPartitionReassignments,
    ApiKey::AlterReplicaLogDirs,
    ApiKey::ListConfigResources,
    ApiKey::UpdateFeatures,
    ApiKey::CreateDelegationToken,
    ApiKey::RenewDelegationToken,
    ApiKey::ExpireDelegationToken,
    ApiKey::DescribeDelegationToken,
];

/// The APIs of client telemetry (KIP-714), served only when `Config::client_telemetry` is on.
const TELEMETRY: &[ApiKey] = &[ApiKey::GetTelemetrySubscriptions, ApiKey::PushTelemetry];

/// The broker, over a file system (the real one, or a simulated disk in tests).
#[derive(Debug)]
pub struct Broker<F: Fs = RealFs> {
    pub(crate) fs: F,
    pub(crate) config: Config,
    /// The broker-wide defaults in force: the flags, as AlterConfigs on the broker has changed them.
    pub(crate) defaults: crate::Live,
    pub(crate) meta: Arc<MetaStore>,
    pub(crate) partitions: Partitions<F>,
    pub(crate) groups: Groups,
    /// The transactional ids.
    pub(crate) txns: crate::txn::Txns,
    /// When the coordinator next has a step to take on its own.
    pub(crate) txn_alarm: crate::txn::Alarm,
    /// The share groups' share-partitions and sessions (KIP-932). Empty until a share group fetches.
    pub(crate) shares: crate::share::Shares,
    /// Internal topics of streams groups whose creation failed lately (empty unless one did).
    pub(crate) streams_topic_failures: crate::handlers::StreamsTopicFailures,
    /// The configs set on groups (resource type GROUP).
    pub(crate) group_configs: crate::group_configs::GroupConfigs,
    /// When this run began, in milliseconds since the epoch.
    pub(crate) started_ms: i64,
    /// Whether the data directory was new when this run opened it (there was no metadata database).
    #[cfg_attr(not(feature = "inspect"), allow(dead_code))]
    pub(crate) first_start: bool,
    /// Counts changes to the set of topics that a waiting fetch must notice (a deletion).
    pub(crate) topics_changed: tokio::sync::watch::Sender<u64>,
    /// What the last stop vouched for.
    stop: StopState,
    /// Held for the whole of a topic's creation or deletion: a name freed by a delete is not made again until the
    /// delete has cleared the old topic's partitions, which are named the same.
    pub(crate) topic_admin: tokio::sync::Mutex<()>,
    /// Held for the whole of a change to the configs of a topic or of the broker: what is changed is worked out from what
    /// is there, so two changes at once would each be worked out from the same old configs and one would undo the other.
    pub(crate) config_admin: tokio::sync::Mutex<()>,
    /// What the ACLs allow each caller to do: the set in force, and the rules to apply it with.
    pub(crate) authz: Authorizer,
    /// Held for the whole of a change to the ACLs, from the set it starts from to the one swapped in: a change is
    /// worked out from the ACLs there are, so two at once would each start from the same set and one would be lost.
    pub(crate) acl_admin: tokio::sync::Mutex<()>,
    /// The users that can log in: the ones configured at start, and the SCRAM credentials stored over the API.
    pub(crate) users: Arc<kafka_auth::Users>,
    /// Held for the whole of a change to the stored credentials, from the snapshot it starts from to the one swapped
    /// in, for the reason `acl_admin` is.
    pub(crate) user_admin: tokio::sync::Mutex<()>,
    /// The delegation tokens in force (none while tokens are off).
    pub(crate) tokens: crate::tokens::Tokens,
    /// Held for the whole of a change to the tokens, for the reason `acl_admin` is.
    pub(crate) token_admin: tokio::sync::Mutex<()>,
    /// The client quotas set, and what each client has used of them. Nothing is metered while none is set.
    pub(crate) quotas: crate::quotas::Quotas,
    /// Held for the whole of a change to the quotas, from the set it starts from to the one put in force, for the reason
    /// `acl_admin` is.
    pub(crate) quota_admin: tokio::sync::Mutex<()>,
    /// Set when the broker is stopping: a round of cleaning that is running gives up (it is looked at between batches).
    pub(crate) stop_cleaning: Arc<std::sync::atomic::AtomicBool>,
    /// The clients that have reported on themselves, and the gate that keeps them to their interval. Empty, and
    /// allocating nothing, until a client first asks.
    pub(crate) telemetry: crate::telemetry::Telemetry,
    /// What the cleaner and the log sweeper last did, for the console to say; empty until one has.
    pub(crate) log_notes: crate::log_notes::LogNotes,
    /// How many times a background task that sleeps until it has something to do (the transaction coordinator, the closer
    /// of quiet partitions) has woken to do it: what the tests of an idle broker count.
    pub(crate) wakes: std::sync::atomic::AtomicU64,
}

/// Says what was found of the metadata database's permissions, if anything needs saying.
fn say_file_mode(mode: FileMode) {
    match mode {
        FileMode::Private => {}
        FileMode::Narrowed => tracing::info!(
            "the metadata database (it holds SCRAM keys) was readable by group or others and is now readable by its owner only"
        ),
        FileMode::Wide => tracing::warn!(
            "the metadata database (it holds SCRAM keys) is readable by group or others and could not be narrowed: run chmod 600 on meta.redb"
        ),
    }
}

impl<F: Fs> Broker<F> {
    /// Opens the broker's state under `config.data_dir`, making it if it is not there.
    ///
    /// # Errors
    /// The data directory or the metadata database cannot be made or read.
    #[expect(
        clippy::too_many_lines,
        reason = "every part of the broker's state, opened in the order each needs the others"
    )]
    pub fn open(fs: F, mut config: Config) -> Result<Self, BrokerError> {
        // The console's own principal is a super user of every broker; nobody else can be it.
        config
            .super_users
            .insert(kafka_auth::Principal::console().as_str().to_owned());
        kafka_storage::fs::create_dirs_durably(&fs, &config.data_dir)?;
        // A data directory with no metadata database is a new one: its "last stop" is no stop at all.
        let first_start = !fs
            .list_dir(&config.data_dir)?
            .iter()
            .any(|e| e.name.starts_with("meta.redb"));
        let meta = Arc::new(MetaStore::open(&fs, &config.data_dir)?);
        say_file_mode(meta.file_mode());
        // Read, and removed before anything is written: a marker that came back after a power cut would vouch for a
        // log this run was in the middle of writing.
        let stop = StopState::begin(&fs, &config.data_dir)?;
        let defaults = crate::Live::new(config.defaults, stored_configs(&meta, config.node_id)?);
        let partitions = Partitions::new(
            fs.clone(),
            config.clone(),
            defaults.clone(),
            stop.clone(),
            Arc::clone(&meta),
        );
        let authz = Authorizer::new(
            meta.acls()?,
            config.acl_default_allow,
            config.super_users.clone(),
        );
        let users = Arc::clone(&config.users);
        crate::users::load(&meta, &users)?;
        let tokens = crate::tokens::load(&meta, &config.delegation_tokens, &users)?;
        let quotas = crate::quotas::Quotas::load(meta.quotas()?);
        let millis = |d: std::time::Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
        let meta_txns = meta.txns()?;
        let group_configs = crate::group_configs::GroupConfigs::load(meta.group_configs()?);
        let groups = Groups::new(
            Settings {
                initial_delay_ms: millis(config.group_initial_rebalance_delay),
                consumer: ConsumerConfig {
                    session_ms: millis(config.consumer_session_timeout),
                    assign_interval_ms: millis(config.consumer_assignment_interval),
                },
                ids: member_ids,
            },
            Arc::clone(&meta),
        );
        Ok(Self {
            fs,
            config,
            defaults,
            meta,
            partitions,
            groups,
            txns: crate::txn::Txns::load(meta_txns),
            txn_alarm: crate::txn::Alarm::default(),
            shares: crate::share::Shares::new(crate::group_configs::defaults::MAX_SESSIONS),
            group_configs,
            streams_topic_failures: crate::handlers::StreamsTopicFailures::default(),
            started_ms: crate::clock::now().get(),
            first_start,
            topics_changed: tokio::sync::watch::channel(0).0,
            stop,
            topic_admin: tokio::sync::Mutex::new(()),
            config_admin: tokio::sync::Mutex::new(()),
            authz,
            acl_admin: tokio::sync::Mutex::new(()),
            users,
            user_admin: tokio::sync::Mutex::new(()),
            tokens,
            token_admin: tokio::sync::Mutex::new(()),
            quotas,
            quota_admin: tokio::sync::Mutex::new(()),
            stop_cleaning: Arc::default(),
            telemetry: crate::telemetry::Telemetry::default(),
            log_notes: crate::log_notes::LogNotes::default(),
            wakes: std::sync::atomic::AtomicU64::new(0),
        })
    }

    /// Stops cleanly: every open partition is flushed and closed, and the stop is recorded so that the next start
    /// need not distrust what it finds. The caller has stopped the server first, so nothing new is opening.
    ///
    /// # Errors
    /// The record of the stop could not be written; the next start then distrusts every partition, which is slower
    /// and safe.
    pub async fn shutdown(&self) -> Result<(), BrokerError> {
        self.stop_cleaning
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let closed = self.partitions.close_all().await;
        let data = &self.config.data_dir;
        // What this stop cannot vouch for. A partition this run opened is as its last close left it, whatever the
        // last stop said of it; one this run never opened is as the last stop left it.
        let not_covered: Vec<String> = blocking::run(|| self.fs.list_dir(data))?
            .into_iter()
            .filter(|e| e.is_dir)
            .map(|e| e.name)
            .filter(|n| {
                closed.get(n).copied().unwrap_or_else(|| self.stop.trust(n)) == Trust::Unvouched
            })
            .collect();
        blocking::run(|| record_clean_stop(&self.fs, data, &not_covered))?;
        Ok(())
    }

    /// How many times the background tasks that sleep until they have something to do have woken to do it (the transaction
    /// coordinator's looks, the closer's passes over the open partitions). An idle broker adds none.
    #[must_use]
    pub fn background_wakes(&self) -> u64 {
        self.wakes.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn woke(&self) {
        self.wakes
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// How many partitions have their files open now (never more than `max_open_partitions` plus those a request
    /// is holding).
    #[must_use]
    pub fn open_partitions(&self) -> usize {
        self.partitions.open_count()
    }

    /// Whether the last stop was clean (the console's view says so).
    #[cfg(feature = "inspect")]
    pub(crate) fn stop_was_clean(&self) -> bool {
        self.stop.was_clean()
    }

    /// The APIs this broker serves.
    #[must_use]
    pub fn served(&self) -> ApiSet {
        let served = ApiSet::of(SERVED);
        if self.config.client_telemetry {
            TELEMETRY.iter().fold(served, |set, key| set.with(*key))
        } else {
            served
        }
    }

    /// Whether client telemetry is on: the two APIs are served and the version profile may list them.
    #[must_use]
    pub fn client_telemetry(&self) -> bool {
        self.config.client_telemetry
    }

    /// This broker's cluster id and node id, which a v5 ApiVersions may name (KIP-1242).
    #[must_use]
    pub fn identity(&self) -> (&str, i32) {
        (&self.config.cluster_id, self.config.node_id)
    }

    /// Whether the versions Kafka marks unstable are offered (`Config::unstable_api_versions`).
    #[must_use]
    pub fn unstable_api_versions(&self) -> bool {
        self.config.unstable_api_versions
    }

    /// The metadata database, for what keeps its records beside the broker's: the schema registry (`kafka-registry`).
    #[must_use]
    pub fn meta(&self) -> &Arc<MetaStore> {
        &self.meta
    }

    /// How many ACLs are in force now: one atomic load, cheap enough for every console request. A change is
    /// counted before its CreateAcls or DeleteAcls is answered.
    #[must_use]
    pub fn acl_count(&self) -> usize {
        self.authz.len()
    }

    /// The count of ACLs in force, told after each change (the console logs when its door closes or opens).
    #[must_use]
    pub fn acl_changes(&self) -> tokio::sync::watch::Receiver<usize> {
        self.authz.watch()
    }
}

/// The broker configs set before the last stop: for all brokers, and for this one.
fn stored_configs(meta: &MetaStore, node_id: i32) -> Result<crate::configs::Dynamic, BrokerError> {
    let mut out = crate::configs::Dynamic::default();
    for ((scope, name), value) in meta.broker_configs()? {
        if scope.is_empty() {
            out.cluster.insert(name, value);
        } else if scope == node_id.to_string() {
            out.own.insert(name, value);
        }
    }
    Ok(out)
}
