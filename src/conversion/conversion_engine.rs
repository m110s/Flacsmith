use crate::conversion::AudioConverter;
use crate::models::{AudioFile, ConversionProfile};
use rayon::prelude::*;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

#[derive(Debug, Clone)]
pub enum ConversionStatus {
    Pending,
    Success,
    #[allow(dead_code)]
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct ConversionTask {
    pub audio_file: AudioFile,
    pub output_path: PathBuf,
    pub status: ConversionStatus,
}

#[derive(Debug, Clone)]
pub struct ConversionEngine {
    tasks: Arc<Mutex<Vec<ConversionTask>>>,
    profile: ConversionProfile,
    cover_path: Option<PathBuf>,
    clean_foreign_tags: bool,
    preserve_prefixes: Vec<String>,
    start_time: Arc<Mutex<Option<Instant>>>,
}

impl ConversionEngine {
    /// In-place konverzija: originali su već pomereni u `Original/`, a izlazne putanje
    /// su UNAPRED izračunate (root folder). Prima parove (pomeren `AudioFile` čiji `path`
    /// pokazuje na `Original/`, izlazna putanja u root-u). Brisanje originala nije stvar
    /// engine-a — njime upravlja prozor (ručno dugme ili auto po podešavanju).
    pub fn new_in_place(
        files_with_outputs: Vec<(AudioFile, PathBuf)>,
        profile: ConversionProfile,
        cover_path: Option<PathBuf>,
        clean_foreign_tags: bool,
        preserve_prefixes: Vec<String>,
    ) -> Self {
        let tasks = files_with_outputs
            .into_iter()
            .map(|(audio_file, output_path)| ConversionTask {
                audio_file,
                output_path,
                status: ConversionStatus::Pending,
            })
            .collect();

        Self {
            tasks: Arc::new(Mutex::new(tasks)),
            profile,
            cover_path,
            clean_foreign_tags,
            preserve_prefixes,
            start_time: Arc::new(Mutex::new(None)),
        }
    }

    pub fn start(&self, thread_count: u32) {
        let tasks = Arc::clone(&self.tasks);
        let profile = self.profile;
        let cover_path = self.cover_path.clone();
        let clean = self.clean_foreign_tags;
        let preserve = self.preserve_prefixes.clone();
        let start_time = Arc::clone(&self.start_time);

        // Save start time
        *start_time.lock().unwrap() = Some(Instant::now());

        thread::spawn(move || {
            // Build thread pool
            rayon::ThreadPoolBuilder::new()
                .num_threads(thread_count as usize)
                .build()
                .unwrap()
                .install(|| {
                    Self::process_tasks(tasks, profile, cover_path, clean, preserve);
                });
        });
    }

    fn process_tasks(
        tasks: Arc<Mutex<Vec<ConversionTask>>>,
        profile: ConversionProfile,
        cover_path: Option<PathBuf>,
        clean_foreign_tags: bool,
        preserve_prefixes: Vec<String>,
    ) {
        // Get all tasks as indexed list
        let task_list: Vec<(usize, AudioFile, PathBuf)> = {
            let tasks = tasks.lock().unwrap();
            tasks
                .iter()
                .enumerate()
                .map(|(idx, task)| (idx, task.audio_file.clone(), task.output_path.clone()))
                .collect()
        };

        let total = task_list.len();

        // Process in parallel with rayon
        task_list
            .par_iter()
            .for_each(|(idx, audio_file, output_path)| {
                println!(
                    "Converting [{}/{}]: {}",
                    idx + 1,
                    total,
                    audio_file.output_stem()
                );

                // Create output directory
                if let Some(parent) = output_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }

                // Convert
                let result = AudioConverter::convert(
                    audio_file,
                    output_path,
                    profile,
                    cover_path.as_deref(),
                    clean_foreign_tags,
                    &preserve_prefixes,
                );

                // Update status
                let mut tasks = tasks.lock().unwrap();
                match result {
                    Ok(_) => {
                        tasks[*idx].status = ConversionStatus::Success;
                    }
                    Err(e) => {
                        tasks[*idx].status = ConversionStatus::Failed(e);
                    }
                }
            });

        println!("All conversions complete!");
    }

    pub fn get_progress(&self) -> (usize, usize) {
        let tasks = self.tasks.lock().unwrap();
        let completed = tasks
            .iter()
            .filter(|t| {
                matches!(
                    t.status,
                    ConversionStatus::Success | ConversionStatus::Failed(_)
                )
            })
            .count();

        (completed, tasks.len())
    }

    pub fn get_elapsed_time(&self) -> Option<std::time::Duration> {
        self.start_time.lock().unwrap().map(|start| start.elapsed())
    }

    /// Returns (successful_count, failed_count)
    pub fn get_results(&self) -> (usize, usize) {
        let tasks = self.tasks.lock().unwrap();
        let success = tasks
            .iter()
            .filter(|t| matches!(t.status, ConversionStatus::Success))
            .count();
        let failed = tasks
            .iter()
            .filter(|t| matches!(t.status, ConversionStatus::Failed(_)))
            .count();
        (success, failed)
    }

    /// Izlazne putanje uspešno konvertovanih fajlova (za auto-reload u listu).
    pub fn get_successful_output_paths(&self) -> Vec<PathBuf> {
        let tasks = self.tasks.lock().unwrap();
        tasks
            .iter()
            .filter(|t| matches!(t.status, ConversionStatus::Success))
            .map(|t| t.output_path.clone())
            .collect()
    }
}
