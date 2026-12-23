//! Explicit saves to an exclusively held folder. Only the manifest switch
//! commits a save. On interruption the previous revision is still readable.

use super::*;
use std::{
    fs::{self, File},
    io::{BufWriter, ErrorKind},
    path::{Path, PathBuf},
};

const WORK: &str = ".figlab-save";

fn directory(path: &Path, create: bool) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(invalid(format!(
            "expected a directory without links: {}",
            path.display()
        ))),
        Err(e) if create && e.kind() == ErrorKind::NotFound => fs::create_dir(path),
        Err(e) => Err(e),
    }
}

// Folder and Stage receive paths made only from checked names. Check
// every existing component, including the parent of a newly created file.
fn checked(root: &Path, path: &str, create: bool) -> io::Result<PathBuf> {
    let mut full = root.to_owned();
    for part in path.split('/') {
        directory(&full, create)?;
        full.push(part);
    }
    match fs::symlink_metadata(&full) {
        Ok(m) if !m.is_file() => Err(invalid(format!(
            "{path}: expected a regular file without links"
        ))),
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(full),
    }
}

fn optional<T>(value: io::Result<T>) -> io::Result<Option<T>> {
    match value {
        Ok(x) => Ok(Some(x)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn input(root: &Path, path: &str) -> io::Result<File> {
    let file = File::open(checked(root, path, false)?)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("expected a regular project file"));
    }
    Ok(file)
}

struct Snapshot<'a> {
    root: &'a Path,
    previous: Option<String>,
}

impl Folder for Snapshot<'_> {
    fn file(&self, path: &str) -> io::Result<(u64, Box<dyn Read>)> {
        let backup = match &self.previous {
            Some(before) => optional(input(self.root, &format!("{before}/{path}")))?,
            None => None,
        };
        let file = match backup {
            Some(file) => file,
            None => input(self.root, path).map_err(|e| at(path, e))?,
        };
        Ok((file.metadata()?.len(), Box::new(file)))
    }
}

fn manifest(root: &Path) -> io::Result<Manifest> {
    let Header::Project(m) = read_json(
        &Snapshot {
            root,
            previous: None,
        },
        MANIFEST,
        LIMIT,
    )?;
    m.check()?;
    Ok(m)
}

/// Read the last complete save. An interruption can leave files from the
/// committed revision in the recovery area. Reading never modifies them.
pub fn open(root: &Path) -> io::Result<Project> {
    let revision = manifest(root)?.revision;
    // Browser writers create empty entries before copying the old files.
    // Only trust those backups once the entire copy has finished.
    let preparing = optional(input(root, &format!("{WORK}/preparing")))?.is_some();
    Project::read(&Snapshot {
        root,
        previous: (!preparing).then(|| format!("{WORK}/{revision}")),
    })
}

// Compare in bounded chunks. Identical files never need a writable stream.
struct Compare {
    original: BufReader<File>,
    same: bool,
}

impl Write for Compare {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut expected = [0; 8192];
        for block in bytes.chunks(expected.len()) {
            if !self.same {
                break;
            }
            let old = &mut expected[..block.len()];
            match self.original.read_exact(old) {
                Ok(()) => self.same = old == block,
                Err(e) if e.kind() == ErrorKind::UnexpectedEof => self.same = false,
                Err(e) => return Err(e),
            }
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Save<'a> {
    root: &'a Path,
    work: PathBuf,
    revision: u64,
    changed: Vec<String>,
    // Keep the original spelling for backups until the manifest changes.
    obsolete: BTreeMap<String, String>,
    new_paths: BTreeSet<String>,
    folder_renames: BTreeMap<PathBuf, PathBuf>,
    parents: BTreeSet<PathBuf>,
}

impl Stage for Save<'_> {
    fn file(
        &mut self,
        path: &str,
        encode: &dyn Fn(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        if let Some((parent, _)) = path.rsplit_once('/') {
            self.parents.insert(self.root.join(parent));
        }
        let key = path.to_lowercase();
        let previous = self.obsolete.get(&key).map(String::as_str);
        if previous != Some(path) {
            self.new_paths.insert(path.to_owned());
            if let Some(dest) = optional(checked(self.root, path, false))?
                && dest.try_exists()?
            {
                // On a case-insensitive volume the new spelling may
                // already resolve to an owned entry. Compare the actual
                // paths, not just spellings, file contents or inode IDs.
                let collision = || invalid(format!("{path}: would overwrite an unrelated file"));
                let old = checked(self.root, previous.ok_or_else(collision)?, false)?;
                if fs::canonicalize(&old)? != fs::canonicalize(&dest)? {
                    return Err(collision());
                }
                if path.ends_with("/_folder.json") {
                    let before = old.parent().unwrap();
                    let after = dest.parent().unwrap();
                    if before.file_name() != after.file_name() {
                        self.folder_renames.insert(before.into(), after.into());
                    }
                }
            }
            // Even identical bytes need the new spelling on disk. The
            // old name stays obsolete so it goes to recovery first.
            return self.stage_file(path, encode);
        }
        self.obsolete.remove(&key);
        if let Some(old) = optional(input(self.root, path))? {
            let mut cmp = Compare {
                original: BufReader::new(old),
                same: true,
            };
            encode(&mut cmp)?;
            if cmp.same && cmp.original.read(&mut [0])? == 0 {
                return Ok(());
            }
        }
        self.stage_file(path, encode)
    }
}

impl Save<'_> {
    fn stage_file(
        &mut self,
        path: &str,
        encode: &dyn Fn(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        let next = checked(&self.work, &format!("next/{path}"), true)?;
        let mut output = BufWriter::with_capacity(65536, File::create_new(next)?);
        encode(&mut output)?;
        output.flush()?;
        output.get_ref().sync_all()?;
        self.changed.push(path.to_owned());
        Ok(())
    }

    fn prepare(&mut self, project: &Project) -> io::Result<()> {
        project.stage(self, self.revision.max(1))?;
        self.check_parents()?;
        if self.revision > 0 && (!self.changed.is_empty() || !self.obsolete.is_empty()) {
            // Emit a new revision only if a file or manifest field changed.
            if self.changed.last().is_some_and(|path| path == MANIFEST) {
                self.changed.pop();
                fs::remove_file(self.work.join("next").join(MANIFEST))?;
            }
            let revision = self
                .revision
                .checked_add(1)
                .ok_or_else(|| invalid("project revision overflow"))?;
            self.stage_file(MANIFEST, &|out| {
                write_json(
                    out,
                    &Header::Project(project.manifest(revision)),
                    LIMIT as u64,
                )
            })?;
        }
        Ok(())
    }

    // Every data directory has its own _folder.json, so these immediate
    // parents cover all levels of the tree, including unchanged folders.
    // Before installation an owned rename still has the old spelling.
    fn check_parents(&mut self) -> io::Result<()> {
        for (old, new) in &self.folder_renames {
            self.parents.remove(new);
            self.parents.insert(old.clone());
        }
        for path in &self.parents {
            if let Some(actual) = optional(fs::canonicalize(path))?
                && actual.file_name() != path.file_name()
            {
                return Err(invalid(format!(
                    "{}: existing directory has a different spelling",
                    path.display()
                )));
            }
        }
        Ok(())
    }

    // Only an obsolete folder index proves ownership of a directory.
    // Remove children first and never remove any untracked contents.
    fn remove_empty_folders(&self) -> io::Result<()> {
        let folders = self
            .obsolete
            .values()
            .filter_map(|path| path.strip_suffix("/_folder.json"))
            .map(|dir| self.root.join(dir))
            .collect::<BTreeSet<_>>();
        for path in folders.iter().rev() {
            if self.folder_renames.contains_key(path) {
                continue;
            }
            match fs::remove_dir(path) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn install(&self, path: &str, replace: bool) -> io::Result<()> {
        let dest = checked(self.root, path, replace)?;
        if replace && self.new_paths.contains(path) && dest.try_exists()? {
            return Err(invalid(format!("{path}: destination is still occupied")));
        }
        if path != MANIFEST && dest.try_exists()? {
            let backup = checked(&self.work, &format!("{}/{path}", self.revision), true)?;
            fs::rename(&dest, backup)?;
        }
        if replace {
            fs::rename(checked(&self.work, &format!("next/{path}"), false)?, dest)?;
        }
        Ok(())
    }
}

// Determine which paths the last save owns from the manifest and the
// folder indexes. A stray file must never be adopted or removed.
fn inventory(root: &Path, m: &Manifest) -> io::Result<BTreeSet<String>> {
    let mut files = BTreeSet::from([
        MANIFEST.to_owned(),
        "sources.json".into(),
        "history.figc".into(),
    ]);
    files.extend(m.graphs.iter().map(|id| format!("graphs/{id}.json")));
    files.extend(m.procedures.iter().map(|name| format!("procedures/{name}")));
    let snapshot = Snapshot {
        root,
        previous: None,
    };
    let mut pending = vec!["data".to_owned()];
    while let Some(parent) = pending.pop() {
        let path = format!("{parent}/_folder.json");
        let Directory::Folder(dir) = read_json(&snapshot, &path, LIMIT)?;
        if !files.insert(path) {
            return Err(invalid("duplicate data folder"));
        }
        for item in dir.children {
            match item {
                Child::Folder { name } => {
                    validate_name(&name).map_err(bad)?;
                    portable(&name)?;
                    pending.push(format!("{parent}/{name}"));
                }
                Child::Array { name, text } => {
                    validate_name(&name).map_err(bad)?;
                    portable(&name)?;
                    files.insert(format!("{parent}/{name}.json"));
                    let ext = if text { "meta.json" } else { "npy" };
                    files.insert(format!("{parent}/{name}.{ext}"));
                }
                _ => {}
            }
        }
    }
    Ok(files)
}

/// Explicitly save to a new or existing project directory. The caller
/// must have exclusive access to the directory while saving. Return the
/// files written, in publication order. No changes give an empty list.
/// If installation stops, open the committed snapshot and save a copy
/// in another directory. Never overwrite a pending recovery area.
pub fn save(root: &Path, project: &Project) -> io::Result<Vec<String>> {
    save_with(root, project, |_| Ok(()))
}

fn save_with(
    root: &Path,
    project: &Project,
    before: impl Fn(&str) -> io::Result<()>,
) -> io::Result<Vec<String>> {
    directory(root, true)?;
    let work = root.join(WORK);
    fs::create_dir(&work)?;
    let mut stage = Save {
        root,
        work,
        revision: 0,
        changed: Vec::new(),
        obsolete: BTreeMap::new(),
        new_paths: BTreeSet::new(),
        folder_renames: BTreeMap::new(),
        parents: BTreeSet::new(),
    };
    let mut prepare = || -> io::Result<()> {
        if let Some(m) = optional(manifest(root))? {
            stage.revision = m.revision;
            for path in inventory(root, &m)? {
                if stage.obsolete.insert(path.to_lowercase(), path).is_some() {
                    return Err(invalid("duplicate project paths"));
                }
            }
        }
        stage.prepare(project)
    };
    if let Err(e) = prepare() {
        fs::remove_dir_all(&stage.work)?;
        return Err(e);
    }
    for path in stage.obsolete.values() {
        before(path)?;
        stage.install(path, false)?;
    }
    stage.remove_empty_folders()?;
    // Change the physical folder spelling too. A copy of this project
    // must also open on volumes where case matters.
    for (old, new) in &stage.folder_renames {
        fs::rename(old, new)?;
    }
    for path in &stage.changed {
        before(path)?;
        stage.install(path, true)?;
    }
    fs::remove_dir_all(&stage.work)?;
    Ok(stage.changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use figlab_core::{
        data::{Array, Samples},
        shaped::Shape,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "figlab-project-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn values(n: u16) -> Array {
        Array::new(Shape::Vector(40000), Samples::Uint16(vec![n; 40000])).unwrap()
    }

    fn initial() -> Project {
        let mut p = Project::new(1);
        p.store.insert_array("spectrum", values(1), Reject).unwrap();
        p.store
            .insert_variable("k", Variable::Number(2.), Reject)
            .unwrap();
        p
    }

    fn bars(kind: Bars, x: &str, y: &str) -> Model {
        use figlab_graph::{Operation, Trace, apply, model::Mode};
        let mut graph = Graph::new("figure", "60mm", "45mm").unwrap();
        graph.axes.bars = Some(kind);
        let mut trace = Trace::line("bars", &format!("root.{x}"), &format!("root.{y}")).unwrap();
        trace.style.mode = Mode::Bars;
        apply(
            &Model::try_from(vec![graph]).unwrap(),
            Operation::AddTrace {
                graph: Name::new("figure").unwrap(),
                trace,
                replace: false,
            },
        )
        .unwrap()
        .0
    }

    #[test]
    fn check_bar_bindings_on_both_save_and_open() {
        let temp = Temp::new();
        let path = &temp.0;
        let mut p = Project::new(1);
        let labels = vec!["a".into(), "b".into()];
        let categories = || Samples::Text(vec![Some("a".into()), Some("b".into())]);
        for (name, shape, data) in [
            ("cat", Shape::Vector(2), categories()),
            (
                "mat",
                Shape::Matrix {
                    columns: 1,
                    rows: 2,
                },
                categories(),
            ),
            ("x", Shape::Vector(2), Samples::Float64(vec![0., 2.])),
            ("y", Shape::Vector(2), Samples::Float64(vec![1., 3.])),
            ("short", Shape::Vector(1), Samples::Float64(vec![0.])),
        ] {
            p.store
                .insert_array(name, Array::new(shape, data).unwrap(), Reject)
                .unwrap();
        }
        let group = Bars::Group {
            labels: labels.clone(),
        };
        let stack = Bars::Stack {
            labels: labels.clone(),
        };
        let count = Bars::Count { labels };
        let hist = Bars::Histogram { bins: 2, width: 1. };
        for (kind, x, y) in [
            (group.clone(), "cat", "y"),
            (stack.clone(), "cat", "y"),
            (count.clone(), "cat", "cat"),
            (hist.clone(), "x", "x"),
        ] {
            p.graphs = bars(kind, x, y);
            save(path, &p).unwrap();
            assert_eq!(open(path).unwrap().graphs, p.graphs);
        }
        for (kind, x, y) in [
            (group.clone(), "x", "y"),
            (stack.clone(), "cat", "cat"),
            (stack, "cat", "short"),
            (group, "mat", "y"),
            (count.clone(), "x", "x"),
            (count, "cat", "y"),
            (hist.clone(), "cat", "cat"),
            (hist, "x", "y"),
        ] {
            p.graphs = bars(kind, x, y);
            assert!(save(path, &p).is_err());
            let graph = &p.graphs.graphs()[0];
            fs::write(
                path.join("graphs/figure.json"),
                serde_json::to_vec(graph).unwrap(),
            )
            .unwrap();
            assert!(open(path).is_err());
        }
    }

    fn named(name: &str) -> Project {
        let mut p = Project::new(1);
        p.store.create_folder(name, Reject).unwrap();
        p.store
            .insert_array(&format!("{name}.{name}"), values(4), Reject)
            .unwrap();
        p.procedures
            .insert(format!("{name}.figf"), b"fn f(x) = x\n".to_vec());
        p.graphs = Model::try_from(vec![Graph::new(name, "60mm", "45mm").unwrap()]).unwrap();
        p
    }

    fn assert_spelling(target: &Path) {
        assert!(
            fs::read_dir(target.parent().unwrap())
                .unwrap()
                .any(|d| d.unwrap().file_name() == target.file_name().unwrap()),
            "{}",
            target.display()
        );
    }

    #[test]
    fn case_only_renames_keep_the_requested_spelling_on_disk() {
        let temp = Temp::new();
        let path = &temp.0;
        save(path, &named("rate")).unwrap();
        let next = named("Rate");
        let written = save(path, &next).unwrap();
        for item in [
            "data/Rate",
            "data/Rate/Rate.npy",
            "data/Rate/Rate.json",
            "graphs/Rate.json",
            "procedures/Rate.figf",
        ] {
            let target = path.join(item);
            assert_spelling(&target);
            if target.is_file() {
                assert!(written.iter().any(|p| p == item));
            }
        }
        let loaded = open(path).unwrap();
        assert_eq!(loaded.store.index(), next.store.index());
        assert_eq!(loaded.procedures, next.procedures);
        assert_eq!(loaded.graphs, next.graphs);
        assert!(save(path, &loaded).unwrap().is_empty());
    }

    #[test]
    fn deleting_then_recreating_a_folder_can_change_its_case() {
        let temp = Temp::new();
        let path = &temp.0;
        let mut original = named("rate");
        original.store.create_folder("rate.inner", Reject).unwrap();
        original.store.create_folder("other", Reject).unwrap();
        save(path, &original).unwrap();
        fs::create_dir(path.join("data/untracked")).unwrap();
        let foreign = path.join("data/other/foreign");
        fs::write(&foreign, b"keep").unwrap();

        save(path, &Project::new(1)).unwrap();
        assert!(!path.join("data/rate").exists());
        assert!(path.join("data/untracked").is_dir());
        assert_eq!(fs::read(&foreign).unwrap(), b"keep");

        let next = named("Rate");
        save(path, &next).unwrap();
        assert_spelling(&path.join("data/Rate"));
        assert_eq!(open(path).unwrap().store.index(), next.store.index());
    }

    #[test]
    fn stop_before_installing_into_an_unowned_case_alias() {
        let mut next = named("Rate");
        next.store.create_folder("Rate.child", Reject).unwrap();
        for (existing, requested) in [
            ("data/rate", "data/Rate"),
            ("data/Rate/CHILD", "data/Rate/child"),
            ("DATA", "data"),
            ("GRAPHS", "graphs"),
            ("PROCEDURES", "procedures"),
        ] {
            let temp = Temp::new();
            let path = &temp.0;
            let foreign = path.join(existing);
            fs::create_dir_all(&foreign).unwrap();
            let target = path.join(requested);
            if target.exists() {
                assert!(save(path, &next).is_err(), "{existing}");
                assert!(!path.join(MANIFEST).exists());
                assert!(!path.join(WORK).exists());
            } else {
                // On a case-sensitive volume the two names are distinct.
                save(path, &next).unwrap();
                assert_spelling(&target);
            }
            assert_spelling(&foreign);
            assert_eq!(fs::read_dir(&foreign).unwrap().count(), 0);
        }
    }

    #[test]
    fn recovery_uses_backups_after_removing_a_directory() {
        let temp = Temp::new();
        let path = &temp.0;
        let original = named("rate");
        save(path, &original).unwrap();
        let interrupted = save_with(path, &Project::new(1), |file| {
            if file == MANIFEST {
                Err(io::Error::other("stop before the commit"))
            } else {
                Ok(())
            }
        });
        assert!(interrupted.is_err());
        assert!(!path.join("data/rate").exists());
        let recovered = open(path).unwrap();
        assert_eq!(recovered.store.index(), original.store.index());
        assert_eq!(
            recovered.store.data("rate.rate").unwrap().samples(),
            values(4).samples()
        );
    }

    #[test]
    fn a_case_variant_owned_by_someone_else_is_not_an_alias() {
        let temp = Temp::new();
        let path = &temp.0;
        save(path, &named("rate")).unwrap();
        let new = path.join("procedures/Rate.figf");
        if !new.exists() {
            // On case-sensitive volumes even the same inode can have a
            // separate, untracked directory entry under the new spelling.
            fs::hard_link(path.join("procedures/rate.figf"), &new).unwrap();
            assert!(save(path, &named("Rate")).is_err());
            assert!(new.exists());
            fs::remove_file(&new).unwrap();
        }
        let error = save_with(path, &named("Rate"), |file| {
            if file == "procedures/Rate.figf" {
                fs::write(&new, b"unrelated")?;
            }
            Ok(())
        });
        assert!(error.is_err());
        assert_eq!(fs::read(new).unwrap(), b"unrelated");
        let recovered = open(path).unwrap();
        assert_eq!(recovered.procedures, named("rate").procedures);
        assert_eq!(recovered.store.index(), named("rate").store.index());
    }

    #[test]
    fn unchanged_files_removed_data_and_foreign_files() {
        let temp = Temp::new();
        let path = temp.0.join("test.figlab");
        let mut p = initial();
        assert_eq!(save(&path, &p).unwrap().last().unwrap(), MANIFEST);
        fs::write(path.join("data/foreign.json"), "user data").unwrap();
        let loaded = open(&path).unwrap();
        assert!(save(&path, &loaded).unwrap().is_empty());
        assert_eq!(manifest(&path).unwrap().revision, 1);
        p.store.assign_variable("k", Variable::Number(3.)).unwrap();
        assert_eq!(save(&path, &p).unwrap(), ["data/_folder.json", MANIFEST]);
        p.store.assign_array("spectrum", &values(7)).unwrap();
        assert_eq!(save(&path, &p).unwrap(), ["data/spectrum.npy", MANIFEST]);
        p.store.set_unit("spectrum", "V".into()).unwrap();
        assert_eq!(save(&path, &p).unwrap(), ["data/spectrum.json", MANIFEST]);
        assert_eq!(
            open(&path).unwrap().store.data("spectrum").unwrap().unit(),
            "V"
        );
        p.store.remove("spectrum", false).unwrap();
        assert_eq!(save(&path, &p).unwrap(), ["data/_folder.json", MANIFEST]);
        assert!(!path.join("data/spectrum.npy").exists());
        assert!(!path.join("data/spectrum.json").exists());
        p.store.insert_array("foreign", values(9), Reject).unwrap();
        assert!(save(&path, &p).is_err());
        assert_eq!(
            fs::read(path.join("data/foreign.json")).unwrap(),
            b"user data"
        );
        assert!(!path.join("data/foreign.npy").exists());
        assert!(!path.join(WORK).exists());
        assert_eq!(manifest(&path).unwrap().revision, 5);
    }

    #[test]
    fn ignore_unfinished_browser_backups() {
        let temp = Temp::new();
        let path = temp.0.join("test.figlab");
        save(&path, &initial()).unwrap();
        fs::create_dir_all(path.join(WORK).join("1/data")).unwrap();
        fs::write(path.join(WORK).join("preparing"), []).unwrap();
        fs::write(path.join(WORK).join("1/data/spectrum.npy"), []).unwrap();
        assert!(open(&path).unwrap().store.data("spectrum").is_ok());
    }

    #[test]
    fn interrupted_install_reads_the_previous_snapshot() {
        let temp = Temp::new();
        let path = temp.0.join("test.figlab");
        let mut p = initial();
        save(&path, &p).unwrap();
        p.store.assign_variable("k", Variable::Number(9.)).unwrap();
        p.store.remove("spectrum", false).unwrap();
        p.sources.insert("raw".into());
        let result = save_with(&path, &p, |file| {
            if file == MANIFEST {
                Err(io::Error::other("stop before the commit"))
            } else {
                Ok(())
            }
        });
        assert!(result.is_err());
        assert!(!path.join("data/spectrum.npy").exists());
        assert!(path.join(WORK).join("1/data/spectrum.npy").is_file());
        let recovered = open(&path).unwrap();
        assert_eq!(
            recovered.store.variable("k").unwrap(),
            &Variable::Number(2.)
        );
        assert_eq!(
            recovered.store.data("spectrum").unwrap().samples(),
            values(1).samples()
        );
        assert!(recovered.sources.is_empty());
        assert!(save(&path, &p).is_err());
        let copy = temp.0.join("copy.figlab");
        save(&copy, &recovered).unwrap();
        assert_eq!(open(&copy).unwrap().store.index(), initial().store.index());
    }

    #[test]
    fn an_incomplete_first_save_has_no_commit() {
        let temp = Temp::new();
        let path = &temp.0;
        assert!(
            save_with(path, &initial(), |file| {
                if file == MANIFEST {
                    Err(io::Error::other("interrupted"))
                } else {
                    Ok(())
                }
            })
            .is_err()
        );
        assert!(!path.join(MANIFEST).exists());
        assert!(open(path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_linked_files_directories_and_recovery_paths() {
        use std::os::unix::fs::symlink;
        let temp = Temp::new();
        let path = temp.0.join("test.figlab");
        save(&path, &initial()).unwrap();
        for name in ["data/spectrum.npy", "data", MANIFEST] {
            let target = path.join(name);
            let outside = temp.0.join("outside");
            fs::rename(&target, &outside).unwrap();
            symlink(&outside, &target).unwrap();
            assert!(open(&path).is_err());
            assert!(save(&path, &initial()).is_err());
            fs::remove_file(&target).unwrap();
            fs::rename(&outside, &target).unwrap();
        }
        symlink(&temp.0, path.join(WORK)).unwrap();
        assert!(open(&path).is_err());
        assert!(save(&path, &initial()).is_err());
    }
}
