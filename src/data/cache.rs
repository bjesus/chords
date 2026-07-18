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

        cache.rebuild_index()?;
        Ok(cache)
    }

    pub fn library_path() -> Result<PathBuf, CacheError> {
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
                        // Read this JSON file and extract the tab_url.
                        if let Ok(file_content) = std::fs::read_to_string(&path) {
                            if let Ok(metadata) = serde_json::from_str::<serde_json::Value>(&file_content) {
                                if let Some(tab_url) = metadata["tab_url"].as_str() {
                                    index.insert(tab_url.to_string(), path);
                                }
                            }
                        }
                    }
                }
            }
        }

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

        // 3. Write txt file
        std::fs::write(&txt_path, &tab.raw_content).map_err(|e| {
            CacheError::Io(format!("Failed to write song text file: {}", e))
        })?;

        // 4. Write json file (excluding raw_content, done automatically via #[serde(skip)])
        let mut tab_to_save = tab.clone();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        tab_to_save.saved_at = Some(now);

        let metadata_json = serde_json::to_string_pretty(&tab_to_save)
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
        let mut sorted_pairs: Vec<(u64, SavedTabSummary)> = Vec::new();

        for json_path in index.values() {
            if !json_path.exists() {
                continue;
            }

            if let Ok(json_str) = std::fs::read_to_string(json_path) {
                if let Ok(tab) = serde_json::from_str::<TabData>(&json_str) {
                    let saved_at = tab.saved_at.unwrap_or(0);
                    sorted_pairs.push((
                        saved_at,
                        SavedTabSummary {
                            tab_url: tab.tab_url,
                            artist_name: tab.artist_name,
                            song_name: tab.song_name,
                        },
                    ));
                }
            }
        }

        // Sort by saved_at DESC (most recently saved first)
        sorted_pairs.sort_by(|a, b| b.0.cmp(&a.0));

        let results: Vec<SavedTabSummary> = sorted_pairs.into_iter().map(|(_, summary)| summary).collect();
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

        // Create a mock TabData
        let tab = TabData {
            raw_content: "G  C  D\nHello world chords".to_string(),
            artist_name: "The Test Artist".to_string(),
            song_name: "A Test Song".to_string(),
            version: 1,
            tab_type: TabType::Chords,
            rating: 4.8,
            difficulty: "Novice".to_string(),
            capo: None,
            tuning: None,
            tab_url: "https://tabs.ultimate-guitar.com/tab/the-test-artist/a-test-song-chords-12345".to_string(),
            alternatives: vec![],
            applicature: None,
            saved_at: None,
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
        assert_eq!(loaded_tab.rating, 4.8);
        assert!(loaded_tab.saved_at.is_some());

        // Verify that files exist on disk
        let artist_dir = temp_dir.join("The Test Artist");
        assert!(artist_dir.exists());
        let txt_file = artist_dir.join("A Test Song - Chords (v1).txt");
        let json_file = artist_dir.join("A Test Song - Chords (v1).json");
        assert!(txt_file.exists());
        assert!(json_file.exists());

        // Verify the content of the text file does not have double JSON serialization
        let txt_content = std::fs::read_to_string(&txt_file).unwrap();
        assert_eq!(txt_content, "G  C  D\nHello world chords");

        // Verify the JSON file does NOT contain the "raw_content" field
        let json_content = std::fs::read_to_string(&json_file).unwrap();
        assert!(!json_content.contains("raw_content"));

        // List saved tabs
        let summaries = cache.list_saved_tabs().expect("Failed to list saved tabs");
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].artist_name, "The Test Artist");
        assert_eq!(summaries[0].song_name, "A Test Song");
        assert_eq!(summaries[0].tab_url, tab.tab_url);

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
}
