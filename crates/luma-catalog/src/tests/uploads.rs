use super::*;
use crate::receipts::{Ledger, Receipt};

#[tokio::test]
async fn receipts_are_atomic_profile_scoped_and_durable() {
    let dir = tempfile::tempdir().unwrap();
    let log = Ledger::new(dir.path(), "321");
    let digest = "7".repeat(64);
    log.destination("11").await.unwrap();
    let (a, b) = tokio::join!(
        log.sending(&digest, "11", "22", None),
        log.sending(&digest, "11", "23", None)
    );
    assert!(a.is_ok() ^ b.is_ok());
    let reboot = Ledger::new(dir.path(), "321");
    let (receipt, dest) = reboot.lookup(&digest).await.unwrap();
    assert_eq!(dest.as_deref(), Some("11"));
    let Receipt::Pending(id) = receipt else {
        panic!("expected ambiguous transfer");
    };
    assert_eq!(
        reboot.inventory(false).await.unwrap(),
        json!({"files":[],"uncertain":1})
    );
    assert_eq!(
        reboot.inventory(true).await.unwrap()["files"][0]["id"],
        digest
    );
    assert!(
        reboot
            .sending(&digest, "11", "24", Some("wrong"))
            .await
            .is_err()
    );
    reboot
        .sending(&digest, "11", "24", Some(&id))
        .await
        .unwrap();
    assert!(reboot.accepted(&digest, &id).await.is_err());
    reboot.accepted(&digest, "24").await.unwrap();
    assert!(matches!(
        log.lookup(&digest).await.unwrap().0,
        Receipt::Accepted(track) if track == "24"
    ));
    assert_eq!(
        Ledger::new(dir.path(), "999")
            .inventory(true)
            .await
            .unwrap(),
        json!({"files":[],"uncertain":0})
    );
}
