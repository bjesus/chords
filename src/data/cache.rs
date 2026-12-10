use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use super::models::*;

/// Thread-safe wrapper around the file-based library cache.
pub struct Cache {
    library_dir: PathBuf,
    index: Mutex<HashMap<String, PathBuf>>,
}

impl Cache {
    /// Open or create the library cache.
    pub fn open() -> Result<Self, CacheError> {
        let library_dir = Self::library_path()?;

        std::fs::create_dir_all(&library_dir).map_err(|e| {
            CacheError::Io(format!("Failed to create library directory: {}", e))
        })?;

        let cache = Cache {
            library_dir,
            index: Mutex::new(HashMap::new()),
        };

        // Run automated migration from SQLite if needed
        cache.run_migration_if_needed()?;

        cache.rebuild_index()?;
        Ok(cache)
    }

    pub fn library_path() -> Result<PathBuf, CacheError> {
        #[cfg(target_os = "android")]
        {
            let shared = PathBuf::from("/storage/emulated/0/Documents/Chords");
            if std::fs::create_dir_all(&shared).is_ok() && std::fs::read_dir(&shared).is_ok() {
                return Ok(shared);
            }
        }
        let data_dir = dirs::data_dir()
            .ok_or_else(|| CacheError::Io("Could not determine data directory".into()))?;
        Ok(data_dir.join("chords").join("library"))
    }

    /// Recursively scan the library directory to find all `.json` files and build the in-memory index.
    fn rebuild_index(&self) -> Result<(), CacheError> {
        let mut index = self.index.lock().unwrap();
        index.clear();

        if !self.library_dir.exists() {
            return Ok(());
        }

        let mut dirs_to_visit = vec![self.library_dir.clone()];
        while let Some(dir) = dirs_to_visit.pop() {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        dirs_to_visit.push(path);
                    } else if path.is_file() && path.extension().map_or(false, |ext| ext == "json") {
                        // Read this JSON file, clean up legacy fields/markup if needed, and index tab_url.
                        if let Ok(file_content) = std::fs::read_to_string(&path) {
                            if let Ok(tab) = serde_json::from_str::<TabData>(&file_content) {
                                if let Ok(clean_json) = serde_json::to_string_pretty(&tab) {
                                    if clean_json != file_content {
                                        let _ = std::fs::write(&path, clean_json);
                                    }
                                }
                                let txt_path = path.with_extension("txt");
                                if let Ok(txt_content) = std::fs::read_to_string(&txt_path) {
                                    let clean_txt =
                                        crate::music::parser::clean_tab_content(&txt_content);
                                    if clean_txt != txt_content {
                                        let _ = std::fs::write(&txt_path, clean_txt);
                                    }
                                }
                                index.insert(tab.tab_url, path);
                            }
                        }
                    }
                }
            }
        }

        Ok(())
    }

    /// Run automated migration from the old SQLite database to the file-based library if `chords.db` exists.
    fn run_migration_if_needed(&self) -> Result<(), CacheError> {
        let old_db = if let Ok(test_path) = std::env::var("CHORDS_TEST_DB_PATH") {
            PathBuf::from(test_path)
        } else {
            match dirs::data_dir() {
                Some(data_dir) => data_dir.join("chords").join("chords.db"),
                None => return Ok(()),
            }
        };

        if !old_db.exists() {
            return Ok(());
        }

        println!("Found old SQLite database at {}. Migrating...", old_db.display());

        // Scope the SQLite connection and statements so they are closed and dropped on Windows
        // before attempting to rename/backup the database file below.
        {
            let conn = rusqlite::Connection::open(&old_db)
                .map_err(|e| CacheError::Io(format!("Failed to open old database for migration: {}", e)))?;

            // 1. Migrate saved tabs
            let table_exists: bool = conn
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='saved_tabs'",
                    [],
                    |row| row.get(0),
                )
                .unwrap_or(0) > 0;

            if table_exists {
                let mut stmt = conn
                    .prepare("SELECT metadata_json, raw_content FROM saved_tabs")
                    .map_err(|e| CacheError::Io(format!("Failed to prepare migration query: {}", e)))?;

                let rows = stmt
                    .query_map([], |row| {
                        let metadata_json: String = row.get(0)?;
                        let raw_content: String = row.get(1)?;
                        Ok((metadata_json, raw_content))
                    })
                    .map_err(|e| CacheError::Io(format!("Failed to query old tabs: {}", e)))?;

                for row in rows {
                    if let Ok((metadata_json, raw_content)) = row {
                        if let Ok(mut tab) = serde_json::from_str::<TabData>(&metadata_json) {
                            tab.raw_content = raw_content;
                            if let Err(e) = self.save_tab(&tab) {
                                eprintln!("Failed to migrate tab '{}' - '{}': {}", tab.artist_name, tab.song_name, e);
                            }
                        }
                    }
                }
            }

            // 2. Migrate artist images
            let images_exists: bool = conn
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='artist_images'",
                    [],
                    |row| row.get(0),
                )
                .unwrap_or(0) > 0;

            if images_exists {
                let mut stmt = conn
                    .prepare("SELECT artist_name, image_data FROM artist_images")
                    .map_err(|e| CacheError::Io(format!("Failed to prepare image migration query: {}", e)))?;

                let rows = stmt
                    .query_map([], |row| {
                        let artist_name: String = row.get(0)?;
                        let image_data: Vec<u8> = row.get(1)?;
                        Ok((artist_name, image_data))
                    })
                    .map_err(|e| CacheError::Io(format!("Failed to query old images: {}", e)))?;

                for row in rows {
                    if let Ok((artist_name, image_data)) = row {
                        self.save_artist_image(&artist_name, &image_data);
                    }
                }
            }
        }

        // Rename the old database file so migration doesn't run again
        let backup_path = old_db.with_extension("db.bak");
        if let Err(e) = std::fs::rename(&old_db, &backup_path) {
            return Err(CacheError::Io(format!(
                "Failed to rename migrated SQLite database to {}: {}",
                backup_path.display(),
                e
            )));
        }

        println!("Successfully migrated database to file-based structure and backed up old database.");
        Ok(())
    }

    // =========================
    // Saved tabs
    // =========================

    pub fn save_tab(&self, tab: &TabData) -> Result<(), CacheError> {
        // 1. Determine directory for artist
        let artist_dir_name = sanitize_filename(&tab.artist_name);
        let artist_dir = self.library_dir.join(&artist_dir_name);
        std::fs::create_dir_all(&artist_dir).map_err(|e| {
            CacheError::Io(format!("Failed to create artist directory: {}", e))
        })?;

        // 2. Determine file names
        let tab_type_name = tab.tab_type.display_name();
        let base_filename = sanitize_filename(&format!("{} - {} (v{})", tab.song_name, tab_type_name, tab.version));
        let txt_path = artist_dir.join(format!("{}.txt", base_filename));
        let json_path = artist_dir.join(format!("{}.json", base_filename));

        // 3. Write clean, printable txt file
        let clean_content = crate::music::parser::clean_tab_content(&tab.raw_content);
        std::fs::write(&txt_path, &clean_content).map_err(|e| {
            CacheError::Io(format!("Failed to write song text file: {}", e))
        })?;

        // 4. Write minimal json metadata file (excluding raw_content via #[serde(skip)])
        let metadata_json = serde_json::to_string_pretty(tab)
            .map_err(|e| CacheError::Io(format!("Failed to serialize metadata: {}", e)))?;

        std::fs::write(&json_path, metadata_json).map_err(|e| {
            CacheError::Io(format!("Failed to write metadata JSON file: {}", e))
        })?;

        // 5. Update index
        let mut index = self.index.lock().unwrap();
        index.insert(tab.tab_url.clone(), json_path);

        Ok(())
    }

    pub fn remove_tab(&self, tab_url: &str) -> Result<(), CacheError> {
        let mut index = self.index.lock().unwrap();
        if let Some(json_path) = index.remove(tab_url) {
            // Delete .json file
            if json_path.exists() {
                let _ = std::fs::remove_file(&json_path);
            }
            // Delete .txt file
            let txt_path = json_path.with_extension("txt");
            if txt_path.exists() {
                let _ = std::fs::remove_file(&txt_path);
            }

            // If the artist directory is empty, remove it
            if let Some(artist_dir) = json_path.parent() {
                if let Ok(entries) = std::fs::read_dir(artist_dir) {
                    let mut has_other_files = false;
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if path.is_file() {
                            let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                            if filename != "artist_image" {
                                has_other_files = true;
                                break;
                            }
                        }
                    }
                    if !has_other_files {
                        // Delete the artist_image file and then the directory
                        let artist_image_path = artist_dir.join("artist_image");
                        if artist_image_path.exists() {
                            let _ = std::fs::remove_file(&artist_image_path);
                        }
                        let _ = std::fs::remove_dir(artist_dir);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn get_saved_tab(&self, tab_url: &str) -> Result<Option<TabData>, CacheError> {
        let index = self.index.lock().unwrap();
        if let Some(json_path) = index.get(tab_url) {
            if !json_path.exists() {
                return Ok(None);
            }

            let json_str = std::fs::read_to_string(json_path).map_err(|e| {
                CacheError::Io(format!("Failed to read JSON metadata file: {}", e))
            })?;

            let mut tab: TabData = serde_json::from_str(&json_str).map_err(|e| {
                CacheError::Io(format!("Failed to deserialize metadata: {}", e))
            })?;

            // Read the corresponding .txt file for raw_content
            let txt_path = json_path.with_extension("txt");
            if txt_path.exists() {
                let raw_content = std::fs::read_to_string(&txt_path).map_err(|e| {
                    CacheError::Io(format!("Failed to read song text file: {}", e))
                })?;
                tab.raw_content = raw_content;
            }

            Ok(Some(tab))
        } else {
            Ok(None)
        }
    }

    pub fn is_saved(&self, tab_url: &str) -> bool {
        let index = self.index.lock().unwrap();
        index.contains_key(tab_url)
    }

    pub fn list_saved_tabs(&self) -> Result<Vec<SavedTabSummary>, CacheError> {
        let index = self.index.lock().unwrap();
        let mut results: Vec<SavedTabSummary> = Vec::new();

        for json_path in index.values() {
            if !json_path.exists() {
                continue;
            }

            if let Ok(json_str) = std::fs::read_to_string(json_path) {
                if let Ok(tab) = serde_json::from_str::<TabData>(&json_str) {
                    results.push(SavedTabSummary {
                        tab_url: tab.tab_url,
                        artist_name: tab.artist_name,
                        song_name: tab.song_name,
                    });
                }
            }
        }

        // Sort A-Z case-insensitively by artist, then song
        results.sort_by(|a, b| {
            a.artist_name
                .to_lowercase()
                .cmp(&b.artist_name.to_lowercase())
                .then_with(|| a.artist_name.cmp(&b.artist_name))
                .then_with(|| {
                    a.song_name
                        .to_lowercase()
                        .cmp(&b.song_name.to_lowercase())
                })
                .then_with(|| a.song_name.cmp(&b.song_name))
        });

        Ok(results)
    }

    // =========================
    // Artist images
    // =========================

    /// Get cached artist image bytes. Returns None if not cached.
    pub fn get_artist_image(&self, artist_name: &str) -> Option<Vec<u8>> {
        let artist_dir_name = sanitize_filename(artist_name);
        let image_path = self.library_dir.join(artist_dir_name).join("artist_image");
        if image_path.exists() {
            std::fs::read(image_path).ok()
        } else {
            None
        }
    }

    /// Save artist image bytes to the cache.
    pub fn save_artist_image(&self, artist_name: &str, image_data: &[u8]) {
        let artist_dir_name = sanitize_filename(artist_name);
        let artist_dir = self.library_dir.join(artist_dir_name);
        if std::fs::create_dir_all(&artist_dir).is_ok() {
            let image_path = artist_dir.join("artist_image");
            let _ = std::fs::write(image_path, image_data);
        }
    }
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            other => other,
        })
        .collect()
}

#[derive(Debug)]
pub enum CacheError {
    Io(String),
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CacheError::Io(msg) => write!(f, "IO error: {}", msg),
        }
    }
}

impl std::error::Error for CacheError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cache_lifecycle() {
        // Create a temporary directory for the library
        let temp_dir = std::env::temp_dir().join(format!("chords_test_{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let cache = Cache {
            library_dir: temp_dir.clone(),
            index: Mutex::new(HashMap::new()),
        };

        // Create a mock TabData with UG markup
        let tab = TabData {
            raw_content: "[tab][ch]G[/ch]  [ch]C[/ch]  [ch]D[/ch]\r\nHello world chords[/tab]".to_string(),
            artist_name: "The Test Artist".to_string(),
            song_name: "A Test Song".to_string(),
            version: 1,
            tab_type: TabType::Chords,
            capo: None,
            tuning: None,
            tab_url: "https://tabs.ultimate-guitar.com/tab/the-test-artist/a-test-song-chords-12345".to_string(),
        };

        // Initially not saved
        assert!(!cache.is_saved(&tab.tab_url));

        // Save the tab
        cache.save_tab(&tab).expect("Failed to save tab");

        // Now it should be saved
        assert!(cache.is_saved(&tab.tab_url));

        // Load the tab
        let loaded = cache.get_saved_tab(&tab.tab_url).expect("Failed to get saved tab");
        assert!(loaded.is_some());
        let loaded_tab = loaded.unwrap();
        assert_eq!(loaded_tab.artist_name, "The Test Artist");
        assert_eq!(loaded_tab.song_name, "A Test Song");
        assert_eq!(loaded_tab.raw_content, "G  C  D\nHello world chords");

        // Verify that files exist on disk
        let artist_dir = temp_dir.join("The Test Artist");
        assert!(artist_dir.exists());
        let txt_file = artist_dir.join("A Test Song - Chords (v1).txt");
        let json_file = artist_dir.join("A Test Song - Chords (v1).json");
        assert!(txt_file.exists());
        assert!(json_file.exists());

        // Verify the text file is clean and printable (no [tab] or [ch] tags)
        let txt_content = std::fs::read_to_string(&txt_file).unwrap();
        assert_eq!(txt_content, "G  C  D\nHello world chords");

        // Verify the JSON file contains only minimal metadata
        let json_content = std::fs::read_to_string(&json_file).unwrap();
        assert!(!json_content.contains("raw_content"));
        assert!(!json_content.contains("applicature"));
        assert!(!json_content.contains("alternatives"));
        assert!(!json_content.contains("rating"));
        assert!(!json_content.contains("difficulty"));
        assert!(!json_content.contains("saved_at"));

        // Save a second tab with lowercase artist name to verify case-insensitive A-Z sorting
        let tab2 = TabData {
            raw_content: "C  G\nSecond song".to_string(),
            artist_name: "boygenius".to_string(),
            song_name: "Cool About It".to_string(),
            version: 1,
            tab_type: TabType::Chords,
            capo: Some("2".to_string()),
            tuning: None,
            tab_url: "/tab/boygenius/cool-about-it-chords-4675835".to_string(),
        };
        cache.save_tab(&tab2).expect("Failed to save second tab");

        // List saved tabs — "boygenius" should sort before "The Test Artist"
        let summaries = cache.list_saved_tabs().expect("Failed to list saved tabs");
        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries[0].artist_name, "boygenius");
        assert_eq!(summaries[1].artist_name, "The Test Artist");
        assert_eq!(summaries[1].song_name, "A Test Song");
        assert_eq!(summaries[1].tab_url, tab.tab_url);

        cache.remove_tab(&tab2.tab_url).expect("Failed to remove second tab");

        // Save artist image
        let mock_image = vec![1, 2, 3, 4, 5];
        cache.save_artist_image("The Test Artist", &mock_image);
        let loaded_image = cache.get_artist_image("The Test Artist");
        assert_eq!(loaded_image, Some(mock_image));

        // Remove the tab
        cache.remove_tab(&tab.tab_url).expect("Failed to remove tab");
        assert!(!cache.is_saved(&tab.tab_url));

        // Since no more songs exist, the artist directory and image should be cleaned up!
        assert!(!artist_dir.exists());

        // Clean up the main temp directory
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_migration() {
        // Create a temporary directory for the library and database
        let temp_dir = std::env::temp_dir().join(format!("chords_mig_test_{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let db_path = temp_dir.join("chords.db");

        // 1. Create a mock SQLite database and tables
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE saved_tabs (
                    tab_url TEXT PRIMARY KEY,
                    artist_name TEXT NOT NULL,
                    song_name TEXT NOT NULL,
                    tab_type TEXT NOT NULL,
                    rating REAL NOT NULL DEFAULT 0.0,
                    raw_content TEXT NOT NULL,
                    metadata_json TEXT NOT NULL,
                    saved_at INTEGER NOT NULL
                );
                CREATE TABLE artist_images (
                    artist_name TEXT PRIMARY KEY,
                    image_data BLOB NOT NULL,
                    fetched_at INTEGER NOT NULL
                );",
            ).unwrap();

            // Insert a saved tab with legacy fields in metadata_json and UG markup in raw_content
            let legacy_metadata_json = serde_json::json!({
                "raw_content": "[tab][ch]C[/ch] [ch]F[/ch] [ch]G[/ch]\r\nMigrated song chords[/tab]",
                "artist_name": "The Migrated Artist",
                "song_name": "Migrated Song",
                "version": 2,
                "tab_type": "Chords",
                "rating": 5.0,
                "difficulty": "Intermediate",
                "capo": "3rd fret",
                "tuning": null,
                "tab_url": "https://tabs.ultimate-guitar.com/tab/the-migrated-artist/migrated-song-chords-987",
                "alternatives": [],
                "applicature": {
                    "C": [{"frets": [0, 1, 0, 2, 3, -1], "fingers": [0, 1, 0, 2, 3, 0]}]
                }
            }).to_string();
            conn.execute(
                "INSERT INTO saved_tabs (tab_url, artist_name, song_name, tab_type, rating, raw_content, metadata_json, saved_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                rusqlite::params![
                    "https://tabs.ultimate-guitar.com/tab/the-migrated-artist/migrated-song-chords-987",
                    "The Migrated Artist",
                    "Migrated Song",
                    "Chords",
                    5.0f64,
                    "[tab][ch]C[/ch] [ch]F[/ch] [ch]G[/ch]\r\nMigrated song chords[/tab]",
                    legacy_metadata_json,
                    1615000000i64,
                ],
            ).unwrap();

            // Insert an artist image
            conn.execute(
                "INSERT INTO artist_images (artist_name, image_data, fetched_at) VALUES (?1, ?2, ?3)",
                rusqlite::params!["The Migrated Artist", vec![10u8, 20u8, 30u8], 1615000000i64],
            ).unwrap();
        }

        // Set the test environment variable override
        std::env::set_var("CHORDS_TEST_DB_PATH", &db_path);

        // 2. Initialize the file cache
        let library_dir = temp_dir.join("library");
        let cache = Cache {
            library_dir: library_dir.clone(),
            index: Mutex::new(HashMap::new()),
        };

        // Run the migration
        cache.run_migration_if_needed().expect("Migration failed");

        // 3. Clear environment variable override
        std::env::remove_var("CHORDS_TEST_DB_PATH");

        // 4. Assert that migration occurred successfully
        // Old DB should be renamed to db.bak
        assert!(!db_path.exists());
        assert!(db_path.with_extension("db.bak").exists());

        // File system structure should be created
        let artist_dir = library_dir.join("The Migrated Artist");
        assert!(artist_dir.exists());

        let txt_file = artist_dir.join("Migrated Song - Chords (v2).txt");
        let json_file = artist_dir.join("Migrated Song - Chords (v2).json");
        assert!(txt_file.exists());
        assert!(json_file.exists());

        let txt_content = std::fs::read_to_string(&txt_file).unwrap();
        assert_eq!(txt_content, "C F G\nMigrated song chords");

        let json_content = std::fs::read_to_string(&json_file).unwrap();
        assert!(!json_content.contains("raw_content")); // should not store content twice
        assert!(!json_content.contains("applicature"));
        assert!(!json_content.contains("alternatives"));

        let migrated_tab: TabData = serde_json::from_str(&json_content).unwrap();
        assert_eq!(migrated_tab.artist_name, "The Migrated Artist");
        assert_eq!(migrated_tab.song_name, "Migrated Song");
        assert_eq!(migrated_tab.version, 2);
        assert_eq!(migrated_tab.capo.as_deref(), Some("3rd fret"));

        // Image should be migrated
        let image_file = artist_dir.join("artist_image");
        assert!(image_file.exists());
        let image_data = std::fs::read(image_file).unwrap();
        assert_eq!(image_data, vec![10, 20, 30]);

        // Clean up
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
