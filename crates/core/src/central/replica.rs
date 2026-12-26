use super::*;

impl Replica {
    /// Preview a script with the same portable file reads as pending work.
    pub fn script_dry_run(&mut self, folder: &folder::Folder, text: &str) -> Result<Value, String> {
        let result = (|| {
            let text = self.stage_script(text)?;
            admit(&Batch::Script(text.clone()), self.session.central_root.as_deref()).map_err(refusal)?;
            let mut scratch = Session::new();
            scratch.adopt_shared(Arc::clone(&self.session.model));
            scratch.make_in(self.session.made_in());
            scratch.no_files = true;
            scratch.central_root = self.session.central_root.clone();
            scratch.central_staging = self.session.central_staging.clone();
            scratch.path = self.session.path.clone();
            // Writer identity, rather than a display name, decides who holds the lease.
            scratch.held = folder
                .leases()
                .iter()
                .filter(|(_, lease)| lease.writer != folder.writer())
                .map(|(&guid, lease)| (guid, lease.author.clone()))
                .collect();
            scratch.script_dry_run(&text)
        })();
        self.prune_staging();
        result
    }

    /// Send the pending work to the folder. Both a rejected batch and a storage error leave the copy and its pending work intact.
    pub fn push_to(&mut self, folder: &mut folder::Folder) -> Result<Result<Accepted, Rejected>, String> {
        let made_in = self.pending_in.clone().unwrap_or_else(|| self.session.made_in());
        if folder.pending_submission().is_none() {
            folder.heartbeat_health()?;
            self.publish_staging(folder)?;
        }
        let reply = folder.submit_in(&self.author, self.version, made_in, Batch::Script(self.pending()))?;
        if reply.is_ok() {
            self.adopt_head(folder.central().head(), folder.version());
            self.lines.clear();
            self.replies.clear();
            self.pending_in = None;
            self.scripts = 0;
            self.prune_staging();
            self.remap();
        }
        Ok(reply)
    }

    /// Catch up with the folder before replaying this copy's pending work.
    pub fn pull_from(&mut self, folder: &mut folder::Folder) -> Result<Vec<ChangeSummary>, String> {
        if folder.pending_submission().is_some() {
            return Err("retry the pending push before pulling to avoid applying its changes twice".into());
        }
        folder.refresh()?;
        folder.include_base(self.version)?;
        let changes = self.pull_with(folder.central(), |replica| {
            let head = if replica.version == folder.version() {
                folder.central().head()
            } else {
                folder.catch_up(&replica.base, replica.version)?.map_or_else(|| folder.central().head(), Arc::new)
            };
            replica.adopt_head(head, folder.version());
            Ok(())
        })?;
        Ok(changes.iter().map(ChangeSummary::from).collect())
    }

    /// Drop the most recent pending line, replaying the remaining work from its original base.
    pub fn undo_pending(&mut self) -> Result<(), String> {
        let Some((_, kept)) = self.lines.split_last() else { return Err("nothing to undo in the pending work".into()) };
        let text: String = kept.iter().map(|line| format!("@{} = {} {}\n", line.name, line.command, line.params)).collect();
        let made_in = self.pending_in.clone().unwrap_or_else(|| self.session.made_in());
        let mut scratch = Session::new();
        scratch.adopt_shared(Arc::clone(&self.base));
        scratch.author = Some(self.author.clone());
        scratch.no_files = true;
        scratch.central_root = self.session.central_root.clone();
        scratch.central_staging = self.session.central_staging.clone();
        scratch.path = self.session.path.clone();
        scratch.make_in(made_in);
        let replies = scratch.script_atomic(&text).map_err(|why| format!("the remaining pending work no longer runs: {why}"))?;

        self.session.make_in(scratch.made_in());
        self.session.adopt_shared(scratch.model);
        let _ = self.lines.pop();
        self.replies = replies;
        if self.lines.is_empty() {
            self.pending_in = None;
            self.scripts = 0;
        }
        self.remap();
        self.prune_staging();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> (tempfile::TempDir, folder::Folder, [Id; 2]) {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new();
        let walls = [1000, 4000].map(|y| {
            let id = session.model.next_id;
            session.execute("wall", &json!({"points": [[0, y], [3000, y]]})).unwrap();
            id
        });
        let folder = folder::Folder::create_at(dir.path(), (*session.model).clone()).unwrap();
        (dir, folder, walls)
    }

    #[test]
    fn undo_pending_keeps_the_copy_when_the_remaining_script_fails() {
        let (_dir, folder, [wall, other]) = shared();
        let mut replica = Replica::join(folder.central(), "writer");
        for id in [wall, other, wall] {
            replica.run("move", &json!({"ids": [id], "by": [0, 10]})).unwrap();
        }
        // Force a failure after the retained script has already run one command.
        replica.lines[1].params = json!({"ids": [99_999_999], "by": [0, 10]});
        let pending = replica.pending();
        let replies = replica.replies().to_vec();
        let model = Arc::clone(&replica.session.model);
        let base = Arc::clone(&replica.base);
        let context = replica.made_in();
        assert!(replica.undo_pending().unwrap_err().contains("remaining pending work"));
        assert_eq!(replica.pending(), pending);
        assert_eq!(replica.replies(), replies);
        assert_eq!(replica.made_in(), context);
        assert_eq!(replica.version(), 0);
        assert!(Arc::ptr_eq(&replica.session.model, &model) && Arc::ptr_eq(&replica.base, &base));
    }

    #[test]
    fn folder_replica_keeps_its_pending_work_on_conflict_or_storage_error() {
        let (dir, mut first, [wall, _]) = shared();
        let mut second = folder::Folder::open_at(dir.path()).unwrap();
        let mut replica = Replica::join(second.central(), "writer-b");
        let params = json!({"ids": [wall], "by": [0, 10]});
        replica.run("move", &params).unwrap();
        let pending = replica.pending();
        let replies = replica.replies().to_vec();
        let model = Arc::clone(&replica.session.model);
        let batch = Batch::Commands(vec![("move".into(), params)]);
        first.submit("writer-a", 0, batch.clone()).unwrap().unwrap();
        let assert_unchanged = |replica: &Replica| {
            assert_eq!(replica.pending(), pending);
            assert_eq!(replica.replies(), replies);
            assert_eq!(replica.version(), 0);
            assert!(Arc::ptr_eq(&replica.session.model, &model));
        };

        let result = replica.push_to(&mut second).unwrap();
        assert!(matches!(result, Err(Rejected::Conflict { with, .. }) if with == [(1, "writer-a".to_string())]));
        assert_unchanged(&replica);

        // The second handle already knows version 1. Damage the next entry to make refresh fail.
        first.submit("writer-a", 1, batch).unwrap().unwrap();
        std::fs::write(dir.path().join("log/00000000000000000002.json"), b"{").unwrap();
        assert!(replica.push_to(&mut second).is_err());
        assert_unchanged(&replica);
    }
}
