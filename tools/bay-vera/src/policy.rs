use ed25519_dalek::SigningKey;
use uuid::{Uuid, Variant};
use vera_crypto::actor::ed25519_did;
use vera_identity::Did;
use vera_modules::acp::{
    AcpModule,
    relationship_values::actor_relationship,
    types::{
        AccessRequest, Actor, Object, Operation, PolicyCmd, PolicyMarshalingType, PolicyRecord,
    },
};

use crate::{Check, Note, Result};

const POLICY: &str = "
name: bay
resources:
  - name: note
    relations:
      - name: recipient
        types: [actor]
    permissions:
      - name: read
        expr: recipient
  - name: status
    relations:
      - name: recipient
        types: [actor]
    permissions:
      - name: read
        expr: recipient
";

// These keys only name principals within one in-memory evaluation. No signatures,
// persisted credentials or claims about how the controller authenticated a Bay.
fn principal() -> Result<Did> {
    let mut seed = [0; 32];
    getrandom::fill(&mut seed)?;
    let key = SigningKey::from_bytes(&seed).verifying_key();
    Ok(Did::new(ed25519_did(key.as_bytes())?)?)
}

fn workspace(text: &str) -> bool {
    Uuid::parse_str(text).is_ok_and(|id| {
        id.get_version_num() == 4
            && id.get_variant() == Variant::RFC4122
            && id.hyphenated().encode_lower(&mut Uuid::encode_buffer()) == text
    })
}

impl Note<'_> {
    fn object(&self, resource: &str) -> Option<Object> {
        if !workspace(self.audience)
            || self.digest.len() != 64
            || !self
                .digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return None;
        }
        Some(Object {
            resource: resource.into(),
            id: format!("{}-{}", self.audience, self.digest),
        })
    }
}

fn projection(owner: &Did, grant: Option<(Object, &Did)>) -> Result<(AcpModule, PolicyRecord)> {
    let mut module = AcpModule::new();
    let policy = module.create_policy(
        owner,
        POLICY,
        PolicyMarshalingType::ShortYaml,
        Default::default(),
    )?;
    if let Some((object, recipient)) = grant {
        let relation = actor_relationship(&object.resource, &object.id, "recipient", recipient)?;
        module.direct_policy_cmd(
            owner,
            policy.policy.id.as_str(),
            PolicyCmd::RegisterObjectWithRelationships {
                object,
                relationships: vec![relation],
            },
        )?;
    }
    Ok((module, policy))
}

pub(super) fn evaluate(check: Check<'_>) -> Result<bool> {
    let resource = match check.kind {
        "note.v1" => "note",
        "status.v1" => "status",
        _ => return Ok(false),
    };
    if check.permission != "read" || !workspace(check.actor) {
        return Ok(false);
    }
    let requested = Note {
        audience: check.audience,
        digest: check.digest,
    };
    let Some(object) = requested.object(resource) else {
        return Ok(false);
    };

    // Rebuild solely from the current host grant. The caller cannot select the
    // policy, submit a tuple, act as the owner, or reuse a decision after revoke.
    let owner = principal()?;
    let actor = principal()?;
    let other;
    let grant = if let Some(grant) = check.grant {
        let Some(approved) = grant.object(resource) else {
            return Ok(false);
        };
        // Name each distinct workspace exactly once in this evaluation.
        let recipient = if grant.audience == check.actor {
            &actor
        } else {
            other = principal()?;
            &other
        };
        Some((approved, recipient))
    } else {
        None
    };
    let (module, policy) = projection(&owner, grant)?;
    let request = AccessRequest {
        actor: Actor(actor),
        operations: vec![Operation {
            object,
            permission: check.permission.into(),
        }],
    };
    Ok(module.query_verify_access_request(policy.policy.id.as_str(), &request)?)
}

#[test]
fn recipient_cannot_delegate_or_manage_the_grant() -> Result<()> {
    let owner = principal()?;
    let reader = principal()?;
    let note = Object {
        resource: "note".into(),
        id: "reviewed".into(),
    };
    let (module, policy) = projection(&owner, Some((note.clone(), &reader)))?;
    let id = policy.policy.id.as_str();
    assert!(module.check_management_authority(&owner, id, &note, "recipient")?);
    assert!(!module.check_management_authority(&reader, id, &note, "recipient")?);
    Ok(())
}
