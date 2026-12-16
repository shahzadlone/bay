//! Disposable paired-guest test, not a Bay runtime or a general replication service.
use defra_node::{Node, NodePermission, PeerKeySource, PincConfig};
use defra_pinc::PincAllowlistConfig;
use identity::{Identity, RawIdentity};
use serde_json::Value;
use std::time::{Duration, Instant};
use std::{env, fs, io, path::Path};

const COLLECTION: &str = "BayOffer";
const QUERY: &str = "query { BayOffer { _docID _version { cid } audience ordinal } }";
const SCHEMA: &str = "type BayOffer { audience: String @immutable ordinal: Int @immutable }";

fn principal() -> RawIdentity {
    RawIdentity::from_private_key(crypto::generate_ed25519().unwrap()).unwrap()
}

fn line() -> String {
    let mut text = String::new();
    io::stdin().read_line(&mut text).unwrap();
    assert!(!text.trim().is_empty());
    text.trim().to_owned()
}

async fn control() -> String {
    let thread = std::thread::spawn(line);
    while !thread.is_finished() {
        edge::testing::edge().sleep(Duration::from_millis(20)).await;
    }
    thread.join().unwrap()
}

fn ticket(row: &Value) -> String {
    format!(
        "{} {}",
        row["_docID"].as_str().unwrap(),
        row["_version"][0]["cid"].as_str().unwrap()
    )
}

fn main() {
    assert_eq!(env::current_exe().unwrap(), Path::new("/replica"));
    let cmd = fs::read_to_string("/proc/cmdline").unwrap();
    assert!(cmd.contains("baylab=sender") || cmd.contains("baylab=receiver"));
    let sender = cmd.contains("baylab=sender");
    let (here, there) = if sender { (1, 2) } else { (2, 1) };
    let address = |side| std::net::SocketAddr::from(([192, 0, 2, side], 43567));
    let seed = defra_pinc::generate_seed().unwrap();
    let id = pinc::node_to_string(&pinc::Identity::from_seed(&seed).unwrap().node_id());
    let path = env::current_dir().unwrap().join("native.key");
    fs::write(&path, seed.as_slice()).unwrap();
    drop(seed);
    println!("NATIVE {id}");
    let peer = line();
    assert_ne!(id, peer);
    defra_pinc::parse_canonical_peer_id(&peer).unwrap();
    let addr = format!("{peer}@{}", address(there));
    let config = PincConfig {
        bind: address(here),
        peer_key: PeerKeySource::File,
        secret_key_path: Some(path),
        allowlist: PincAllowlistConfig::Explicit([peer.clone()].into_iter().collect()),
        load_persisted_collections: false,
        rebroadcast_on_merge: false,
        ..Default::default()
    };
    edge::testing::edge()
        .block_on(trial(config, sender, id, peer, addr))
        .unwrap();
}

async fn trial(config: PincConfig, sender: bool, id: String, peer: String, addr: String) {
    let edge = edge::testing::edge();
    let owner = principal().did().unwrap();
    let node = Node::builder()
        .with_edge(edge.clone())
        .with_pinc(config)
        .with_node_acp_owner(owner.as_str())
        .build()
        .await
        .unwrap();
    let setup = node.with_identity(owner);
    setup.add_collection(SCHEMA).await.unwrap();
    let actor = principal().did().unwrap();
    let mut grants = vec![NodePermission::CollectionGet, NodePermission::DocumentRead];
    if sender {
        grants.push(NodePermission::DocumentUpdate);
    }
    for grant in grants {
        setup
            .add_nac_actor_relationship(grant.as_str(), actor.as_str())
            .await
            .unwrap();
    }
    let client = node.with_identity(actor);
    assert!(
        node.with_identity(principal().did().unwrap())
            .execute(QUERY)
            .await
            .has_errors()
    );
    // The network operator has no document write or schema permission.
    // Anonymous ops cannot replace a request-bound handle under NAC.
    let operator = principal().did().unwrap();
    use NodePermission::{
        P2pCollectionAdd, P2pCollectionDelete, P2pPeerConnect, P2pPeerDisconnect, P2pReplicatorAdd,
        P2pReplicatorDelete,
    };
    let permissions: &[_] = if sender {
        &[
            P2pPeerConnect,
            P2pPeerDisconnect,
            P2pReplicatorAdd,
            P2pReplicatorDelete,
        ]
    } else {
        &[P2pCollectionAdd, P2pCollectionDelete]
    };
    for permission in permissions {
        setup
            .add_nac_actor_relationship(permission.as_str(), operator.as_str())
            .await
            .unwrap();
    }
    let context = defra_core::RequestContext::ambient().with_identity(Some(operator.to_string()));
    let ops = node.p2p_system().unwrap().ops_for(&context);
    assert!(
        node.with_identity(operator)
            .execute(QUERY)
            .await
            .has_errors()
    );
    assert_eq!(ops.local_peer_id().await.unwrap(), id);
    let collections = || vec![COLLECTION.to_owned()];
    if sender {
        assert_eq!(control().await, "subscribed");
        ops.connect_peer(&addr).await.unwrap();
        ops.add_replicator(
            collections(),
            Some(&addr),
            Default::default(),
            Vec::new(),
            None,
        )
        .await
        .unwrap();
        let add = |n| {
            format!(
                "mutation {{ add_BayOffer(input: {{audience: \"{peer}\", ordinal: {n}}}) {{ _docID _version {{ cid }} }} }}"
            )
        };
        let created = client.execute(&add(1)).await;
        assert!(!created.has_errors(), "{:?}", created.errors);
        let expected = ticket(&created.data.unwrap()["add_BayOffer"][0]);
        println!("CREATED {expected}");
        // Wait for independent read-back, not a transport ACK.
        assert_eq!(control().await, "merged");
        ops.remove_replicator(collections(), Some(&addr))
            .await
            .unwrap();
        ops.disconnect_peer(&addr).await.unwrap();
        assert!(!client.execute(&add(2)).await.has_errors());
        let result = client.execute(QUERY).await;
        assert_eq!(
            result.data.unwrap()[COLLECTION].as_array().unwrap().len(),
            2
        );
        println!("RETIRED");
        assert_eq!(control().await, "checked");
    } else {
        let denied = node
            .p2p_system()
            .unwrap()
            .ops()
            .add_collections(collections())
            .await
            .unwrap_err();
        assert!(denied.to_string().contains("add-p2p-collection"));
        ops.add_collections(collections()).await.unwrap();
        println!("SUBSCRIBED");
        let deadline = Instant::now() + Duration::from_secs(20);
        let first = loop {
            let result = client.execute(QUERY).await;
            assert!(!result.has_errors(), "{:?}", result.errors);
            let data = result.data.unwrap();
            let rows = data[COLLECTION].as_array().unwrap();
            if !rows.is_empty() {
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0]["audience"], id);
                assert_eq!(rows[0]["ordinal"], 1);
                break ticket(&rows[0]);
            }
            assert!(Instant::now() < deadline, "no native merge");
            edge.sleep(Duration::from_millis(80)).await;
        };
        println!("MERGED {first}");
        assert_eq!(control().await, "retired");
        ops.remove_collections(collections()).await.unwrap();
        edge.sleep(Duration::from_secs(1)).await;
        let result = client.execute(QUERY).await;
        let data = result.data.unwrap();
        assert_eq!(data[COLLECTION].as_array().unwrap().len(), 1);
        assert_eq!(ticket(&data[COLLECTION][0]), first);
        println!("CHECKED");
    }
}
