use super::*;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use std::{
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use zeroize::Zeroizing;

/// One random key per installation. Its fingerprint guards against restoring
/// an unrelated key or silently rotating after losing the original.
pub struct Vault(LessSafeKey);
impl Vault {
    pub async fn load(
        dir: &Path,
        db: &mut SqliteConnection,
        initializing: bool,
    ) -> anyhow::Result<Self> {
        let path = dir.join("instance.key");
        let stored: Option<String> = sqlx::query_scalar("SELECT fingerprint FROM instance_key")
            .fetch_optional(&mut *db)
            .await?;
        anyhow::ensure!(
            initializing || stored.is_some(),
            "missing instance.key fingerprint"
        );
        let mut key = Zeroizing::new([0u8; 32]);
        if stored.is_none() && !path.try_exists()? {
            getrandom::fill(key.as_mut()).map_err(|_| anyhow::anyhow!("randomness unavailable"))?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)?;
            file.write_all(key.as_ref())?;
            file.sync_all()?;
            fs::File::open(dir)?.sync_all()?;
        }
        let mut file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
            .open(path)?;
        let meta = file.metadata()?;
        anyhow::ensure!(
            meta.is_file() && meta.mode() & 0o077 == 0 && meta.len() == 32 && meta.nlink() == 1,
            "invalid instance.key permissions or format"
        );
        file.read_exact(key.as_mut())?;
        let hash = digest(*key);
        if let Some(expected) = stored {
            anyhow::ensure!(
                hash == expected,
                "instance.key does not match this database"
            );
        } else {
            sqlx::query("INSERT INTO instance_key VALUES(?)")
                .bind(hash)
                .execute(db)
                .await?;
        }
        Ok(Self(LessSafeKey::new(
            UnboundKey::new(&AES_256_GCM, key.as_ref())
                .map_err(|_| anyhow::anyhow!("invalid key"))?,
        )))
    }
    pub fn seal(&self, id: &str, plaintext: &str) -> Result<Vec<u8>> {
        let mut nonce = [0; 12];
        getrandom::fill(&mut nonce).map_err(|_| INTERNAL)?;
        let mut bytes = plaintext.as_bytes().to_vec();
        self.0
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(id.as_bytes()),
                &mut bytes,
            )
            .map_err(|_| INTERNAL)?;
        bytes.extend_from_slice(&nonce);
        Ok(bytes)
    }
    pub fn open(&self, id: &str, mut bytes: Vec<u8>) -> Result<Zeroizing<String>> {
        let offset = bytes.len().checked_sub(12).ok_or(INTERNAL)?;
        let nonce = Nonce::try_assume_unique_for_key(&bytes[offset..]).map_err(|_| INTERNAL)?;
        let plain = self
            .0
            .open_in_place(nonce, Aad::from(id.as_bytes()), &mut bytes[..offset])
            .map_err(|_| INTERNAL)?;
        let len = plain.len();
        bytes.truncate(len);
        Ok(Zeroizing::new(
            String::from_utf8(bytes).map_err(|_| INTERNAL)?,
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn authenticated_encryption_and_missing_key() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let token = secret();
        let blob = app.vault.seal("a", &token).unwrap();
        assert_ne!(app.vault.seal("a", &token).unwrap(), blob);
        assert!(app.vault.open("b", blob.clone()).is_err());
        app.db.close().await;
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        assert_eq!(*app.vault.open("a", blob).unwrap(), token);
        app.db.close().await;
        let file = dir.path().join("instance.key");
        let saved = dir.path().join("original");
        fs::rename(&file, &saved).unwrap();
        assert!(App::open(dir.path().into(), secret()).await.is_err());
        fs::rename(saved, file).unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        sqlx::query("DELETE FROM instance_key")
            .execute(&app.db)
            .await
            .unwrap();
        app.db.close().await;
        assert!(App::open(dir.path().into(), secret()).await.is_err());
        fs::rename(dir.path().join("instance.key"), dir.path().join("lost")).unwrap();
        assert!(App::open(dir.path().into(), secret()).await.is_err());
    }
}
