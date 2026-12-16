//! Disposable server for the Linux catalog proof, not a Bay command.
use std::{env, fs, net::TcpListener, time::Duration};

use defra_node::{HttpConfig, Node, NodePermission};
use identity::{Identity, RawIdentity};

const SCHEMA: &str = r#"type BayObservation {
    event: String @immutable @index(unique: true)
    audience: String @immutable @index
    workspace: String @immutable @index
    ordinal: String @immutable @index
    record: String @immutable
}"#;

fn principal() -> RawIdentity {
    RawIdentity::from_private_key(crypto::generate_ed25519().unwrap()).unwrap()
}

fn main() {
    assert_eq!(env::current_exe().unwrap().to_str(), Some("/node"));
    let edge = edge::testing::edge();
    edge.block_on(async {
        let owner = principal().did().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let node = Node::builder()
            .with_edge(edge.clone())
            .with_node_acp_owner(owner.as_str())
            .with_http(HttpConfig::with_listener(listener).unwrap())
            .build()
            .await
            .unwrap();
        // Only schema and relationship setup use the owner. No owner token.
        let setup = node.with_identity(owner);
        setup.add_collection(SCHEMA).await.unwrap();
        use NodePermission::{CollectionGet, DocumentRead, DocumentUpdate};
        for (role, grants) in [
            ("outsider", &[][..]),
            ("query", &[CollectionGet, DocumentRead]),
            ("rebuild", &[CollectionGet, DocumentRead, DocumentUpdate]),
        ] {
            let key = principal();
            let did = key.did().unwrap();
            for grant in grants {
                setup
                    .add_nac_actor_relationship(grant.as_str(), did.as_str())
                    .await
                    .unwrap();
            }
            let token = identity::new_token(
                &key,
                Duration::from_secs(120),
                Some("bay-catalog.local".into()),
                None,
            )
            .unwrap();
            fs::write(format!("{role}.jwt"), token).unwrap();
        }
        println!("ready {port}");
        std::future::pending::<()>().await;
    })
    .unwrap();
}
