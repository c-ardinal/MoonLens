//! Face-to-face conversation through the real subtitle loop, with
//! scripted speech recognition and a recording translator: which
//! language each utterance is translated into, what the window is told
//! about the speaker, and what speech recognition is asked for.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use async_trait::async_trait;
use moonlens_lib::{
    conversation::Speaker,
    pipeline::Pipeline,
    providers::{
        Capability, Provider, ProviderError, ProviderHandle, TaskInput, TaskOutput,
        TranscriptSegment,
    },
    settings::{schema::Settings, SettingsStore},
    storage::Storage,
    subtitle::{run_loop, Mode, Phase, SubtitleEvent, WindowTarget},
    subtitle_revise::LineIds,
};
use tokio::sync::mpsc;

/// One recognized chunk: the language the engine reports (if it does)
/// and the text.
type Heard = (Option<&'static str>, &'static str);

/// What speech recognition was asked for.
#[derive(Debug, Clone, PartialEq)]
struct Asked {
    hint: Option<String>,
    candidates: Vec<String>,
}

struct ScriptedAsr {
    script: Vec<Heard>,
    calls: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<Asked>>>,
}

#[async_trait]
impl Provider for ScriptedAsr {
    fn id(&self) -> &str {
        "asr"
    }
    fn capabilities(&self) -> &[Capability] {
        &[Capability::Asr]
    }
    fn is_local(&self) -> bool {
        true
    }
    async fn run(&self, input: TaskInput) -> Result<TaskOutput, ProviderError> {
        let TaskInput::Asr {
            language_hint,
            language_candidates,
            ..
        } = input
        else {
            return Err(ProviderError::Other("not speech".into()));
        };
        self.asked.lock().unwrap().push(Asked {
            hint: language_hint,
            candidates: language_candidates,
        });
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let (language, text) = self.script[n];
        Ok(TaskOutput::Transcript {
            segments: vec![TranscriptSegment {
                start_s: 0.0,
                end_s: 1.0,
                text: text.to_string(),
            }],
            language: language.map(str::to_string),
        })
    }
}

/// A translation request: text, source and target language.
type Request = (String, String, String);

struct RecordingTranslator {
    requests: Arc<Mutex<Vec<Request>>>,
}

#[async_trait]
impl Provider for RecordingTranslator {
    fn id(&self) -> &str {
        "tr"
    }
    fn capabilities(&self) -> &[Capability] {
        &[Capability::Translate]
    }
    fn is_local(&self) -> bool {
        true
    }
    async fn run(&self, input: TaskInput) -> Result<TaskOutput, ProviderError> {
        let TaskInput::Translate {
            text,
            source_language,
            target_language,
            ..
        } = input
        else {
            return Err(ProviderError::Other("not a translation".into()));
        };
        let out = format!("[{target_language}] {text}");
        self.requests
            .lock()
            .unwrap()
            .push((text, source_language, target_language));
        Ok(TaskOutput::Text(out))
    }
}

struct Outcome {
    events: Vec<SubtitleEvent>,
    requests: Vec<Request>,
    asked: Vec<Asked>,
}

impl Outcome {
    /// Shown lines: speaker, original, translation.
    fn lines(&self) -> Vec<(Option<Speaker>, &str, &str)> {
        self.events
            .iter()
            .filter_map(|e| match e {
                SubtitleEvent::Chunk {
                    speaker,
                    original,
                    translated,
                    ..
                } => Some((*speaker, original.as_str(), translated.as_str())),
                _ => None,
            })
            .collect()
    }

    /// Sentences translated again as a whole: lines replaced, text,
    /// translation.
    fn corrections(&self) -> Vec<(&[u64], &str, &str)> {
        self.events
            .iter()
            .filter_map(|e| match e {
                SubtitleEvent::Revised(r) => Some((
                    r.replaces.as_slice(),
                    r.original.as_str(),
                    r.translated.as_str(),
                )),
                _ => None,
            })
            .collect()
    }
}

/// The loop running in `mode` over scripted recognition.
struct Rig {
    tx: mpsc::Sender<Vec<i16>>,
    task: tokio::task::JoinHandle<bool>,
    settings: Arc<SettingsStore>,
    calls: Arc<AtomicUsize>,
    events: Arc<Mutex<Vec<SubtitleEvent>>>,
    requests: Arc<Mutex<Vec<Request>>>,
    asked: Arc<Mutex<Vec<Asked>>>,
    /// Audible audio of one chunk.
    tone: Vec<i16>,
    /// Holds the settings file.
    _tmp: tempfile::TempDir,
}

impl Rig {
    /// `queued` is in the audio queue before the loop first reads it.
    fn start(
        mode: Mode,
        target: WindowTarget,
        configure: impl FnOnce(&mut Settings),
        script: Vec<Heard>,
        queued: impl FnOnce(&[i16]) -> Vec<Vec<i16>>,
    ) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let store = SettingsStore::load_from(tmp.path().join("config.toml")).unwrap();
        let mut s = Settings::default();
        s.providers.asr.chain = vec!["asr".into()];
        s.providers.translate.chain = vec!["tr".into()];
        s.subtitle.target_language = "ja".into();
        s.subtitle.conversation_language = "en".into();
        s.subtitle.overlap_seconds = 0.0;
        s.subtitle.block_stock_phrases = false;
        s.subtitle.realtime_correction = false;
        s.subtitle.batch_correction = false;
        configure(&mut s);
        let chunk_samples = (s.subtitle.chunk_seconds * 16_000.0) as usize;
        store.save(s).unwrap();
        let settings = Arc::new(store);

        let calls = Arc::new(AtomicUsize::new(0));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut providers: HashMap<String, ProviderHandle> = HashMap::new();
        providers.insert(
            "asr".into(),
            Arc::new(ScriptedAsr {
                script,
                calls: calls.clone(),
                asked: asked.clone(),
            }),
        );
        providers.insert(
            "tr".into(),
            Arc::new(RecordingTranslator {
                requests: requests.clone(),
            }),
        );
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let pipeline = Arc::new(Pipeline::with_providers(
            settings.clone(),
            storage,
            providers,
        ));

        let tone: Vec<i16> = (0..chunk_samples)
            .map(|i| ((i as f32 * 0.05).sin() * 3000.0) as i16)
            .collect();
        let events = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel::<Vec<i16>>(8);
        for frame in queued(&tone) {
            tx.try_send(frame).unwrap();
        }
        let task = {
            let (events, settings) = (events.clone(), settings.clone());
            tokio::spawn(async move {
                let emit = move |ev: SubtitleEvent| events.lock().unwrap().push(ev);
                let stop = Arc::new(tokio::sync::Notify::new());
                run_loop(
                    &emit,
                    settings,
                    pipeline,
                    rx,
                    stop,
                    mode,
                    target,
                    LineIds::default(),
                )
                .await
            })
        };
        Self {
            tx,
            task,
            settings,
            calls,
            events,
            requests,
            asked,
            tone,
            _tmp: tmp,
        }
    }

    /// The audio ends: what the loop did with all of it.
    async fn finish(self) -> Outcome {
        drop(self.tx);
        assert!(!self.task.await.unwrap());
        let events = self.events.lock().unwrap().clone();
        let requests = self.requests.lock().unwrap().clone();
        let asked = self.asked.lock().unwrap().clone();
        Outcome {
            events,
            requests,
            asked,
        }
    }
}

/// Run the loop in `mode` over one audible chunk per script entry.
/// `between` runs after each chunk is done.
async fn talk(
    mode: Mode,
    configure: impl FnOnce(&mut Settings),
    script: Vec<Heard>,
    between: impl Fn(usize, &SettingsStore),
) -> Outcome {
    talk_in(WindowTarget::default(), mode, configure, script, between).await
}

/// [`talk`] in a window that chose its target language through `target`.
async fn talk_in(
    target: WindowTarget,
    mode: Mode,
    configure: impl FnOnce(&mut Settings),
    script: Vec<Heard>,
    between: impl Fn(usize, &SettingsStore),
) -> Outcome {
    let chunks = script.len();
    let rig = Rig::start(mode, target, configure, script, |_| Vec::new());
    for n in 0..chunks {
        rig.tx.send(rig.tone.clone()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let done = rig.calls.load(Ordering::SeqCst) > n
                    && matches!(
                        rig.events.lock().unwrap().last(),
                        Some(SubtitleEvent::Status {
                            phase: Phase::Waiting
                        })
                    );
                if done {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("chunk processed");
        between(n, &rig.settings);
    }
    rig.finish().await
}

fn request(text: &str, source: &str, target: &str) -> Request {
    (text.into(), source.into(), target.into())
}

#[tokio::test(flavor = "multi_thread")]
async fn each_utterance_is_translated_into_the_language_of_the_other_person() {
    let out = talk(
        Mode::FACE_TO_FACE,
        |_| {},
        vec![
            (Some("ja"), "駅はどこですか。"),
            (Some("en"), "It is over there."),
            (Some("ja"), "ありがとうございます。"),
        ],
        |_, _| {},
    )
    .await;
    assert_eq!(
        out.requests,
        [
            request("駅はどこですか。", "ja", "en"),
            request("It is over there.", "en", "ja"),
            request("ありがとうございます。", "ja", "en"),
        ]
    );
    assert_eq!(
        out.lines(),
        [
            (
                Some(Speaker::Own),
                "駅はどこですか。",
                "[en] 駅はどこですか。"
            ),
            (
                Some(Speaker::Partner),
                "It is over there.",
                "[ja] It is over there."
            ),
            (
                Some(Speaker::Own),
                "ありがとうございます。",
                "[en] ありがとうございます。"
            ),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn recognition_chooses_between_the_two_languages_only() {
    let out = talk(
        Mode::FACE_TO_FACE,
        |s| {
            // The spoken language of the subtitles does not apply.
            s.subtitle.source_language = "fr".into();
            s.subtitle.conversation_language = "zh-Hans".into();
        },
        vec![(Some("zh"), "车站在哪里？")],
        |_, _| {},
    )
    .await;
    assert_eq!(
        out.asked,
        [Asked {
            hint: None,
            candidates: vec!["ja".into(), "zh".into()],
        }]
    );
    // The translator is told the language as it was chosen.
    assert_eq!(out.requests, [request("车站在哪里？", "zh-Hans", "ja")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn subtitles_keep_their_one_direction_and_name_no_speaker() {
    let out = talk(
        Mode::default(),
        |s| s.subtitle.source_language = "en".into(),
        vec![(Some("en"), "Good morning."), (Some("ja"), "おはよう。")],
        |_, _| {},
    )
    .await;
    assert!(out.asked.iter().all(|a| *a
        == Asked {
            hint: Some("en".into()),
            candidates: Vec::new(),
        }));
    assert!(out.requests.iter().all(|(_, s, t)| s == "en" && t == "ja"));
    assert!(out.lines().iter().all(|(speaker, ..)| speaker.is_none()));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_reports_no_language_is_judged_by_the_writing() {
    let out = talk(
        Mode::FACE_TO_FACE,
        |_| {},
        vec![
            (None, "駅はどこですか。"),
            (None, "It is over there, on the left."),
        ],
        |_, _| {},
    )
    .await;
    let speakers: Vec<_> = out.lines().iter().map(|(s, ..)| *s).collect();
    assert_eq!(speakers, [Some(Speaker::Own), Some(Speaker::Partner)]);
    assert_eq!(out.requests[0].2, "en");
    assert_eq!(out.requests[1].2, "ja");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_speaker_ends_the_sentence_in_its_own_languages() {
    let out = talk(
        Mode::FACE_TO_FACE,
        |s| {
            s.subtitle.realtime_correction = true;
            s.subtitle.batch_correction = true;
        },
        vec![
            // One sentence over two chunks, cut off by the answer.
            (Some("ja"), "駅は"),
            (Some("ja"), "どこですか"),
            (Some("en"), "It is over there."),
        ],
        |_, _| {},
    )
    .await;
    // The user's sentence is corrected as a whole, into English, and
    // without the answer; the answer goes into Japanese.
    let own = out
        .corrections()
        .into_iter()
        .find(|(replaces, ..)| replaces.contains(&1))
        .expect("the first sentence is corrected");
    assert_eq!(own.0, [1, 2]);
    assert!(own.1.contains("駅は") && own.1.contains("どこですか"));
    assert!(!own.1.contains("over there"), "{}", own.1);
    assert!(own.2.starts_with("[en] "), "{}", own.2);
    for (text, source, target) in &out.requests {
        let japanese = text.contains('駅') || text.contains("どこ");
        let expected = if japanese { ("ja", "en") } else { ("en", "ja") };
        assert_eq!((source.as_str(), target.as_str()), expected, "{text}");
        assert!(
            !(japanese && text.contains("over")),
            "both speakers in one request: {text}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_partner_language_applies_from_the_next_utterance() {
    let out = talk(
        Mode::FACE_TO_FACE,
        |_| {},
        vec![(Some("ja"), "こんにちは。"), (Some("ja"), "こんにちは。")],
        |n, settings| {
            if n == 0 {
                let mut next = (*settings.snapshot()).clone();
                next.subtitle.conversation_language = "ko".into();
                settings.save(next).unwrap();
            }
        },
    )
    .await;
    assert_eq!(out.requests[0].2, "en");
    assert_eq!(out.requests[1].2, "ko");
    assert_eq!(out.asked[1].candidates, ["ja", "ko"]);
}

/// Both people spoke while the loop was busy: their audio is queued
/// back to back, and only the pause the microphone's gate reported (an
/// empty frame) tells where one stopped. Each is recognized alone, in
/// their own language; one recognition over both would choose a single
/// language and translate both the same way.
#[tokio::test(flavor = "multi_thread")]
async fn queued_turns_are_recognized_one_by_one() {
    let script = vec![
        (Some("ja"), "駅はどこですか。"),
        (Some("en"), "It is over there."),
    ];
    let rig = Rig::start(
        Mode::FACE_TO_FACE,
        WindowTarget::default(),
        |_| {},
        script,
        |tone| {
            // Each shorter than a chunk: together they would fill one.
            let half = tone[..tone.len() / 2].to_vec();
            vec![half.clone(), Vec::new(), half, Vec::new()]
        },
    );
    let out = rig.finish().await;
    assert_eq!(
        out.lines(),
        [
            (
                Some(Speaker::Own),
                "駅はどこですか。",
                "[en] 駅はどこですか。"
            ),
            (
                Some(Speaker::Partner),
                "It is over there.",
                "[ja] It is over there."
            ),
        ]
    );
}

/// Live subtitles have no such pauses: an empty frame is no audio and
/// cuts nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_empty_frame_cuts_nothing_outside_a_conversation() {
    let rig = Rig::start(
        Mode::default(),
        WindowTarget::default(),
        |s| s.subtitle.source_language = "en".into(),
        vec![(None, "Hello there.")],
        |tone| {
            let half = tone[..tone.len() / 2].to_vec();
            vec![half.clone(), Vec::new(), half]
        },
    );
    let out = rig.finish().await;
    assert_eq!(out.asked.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_window_translates_into_the_target_it_chose() {
    let target = WindowTarget::default();
    target.set(Some("en".into()));
    let chosen = target.clone();
    let out = talk_in(
        target,
        Mode::default(),
        |s| s.subtitle.source_language = "fr".into(),
        vec![(None, "Bonjour."), (None, "Merci."), (None, "Au revoir.")],
        move |n, _| match n {
            // Switched in the window: from the next chunk on.
            0 => chosen.set(Some("ko".into())),
            // Back to the configured language.
            1 => chosen.set(None),
            _ => {}
        },
    )
    .await;
    assert_eq!(
        out.requests,
        [
            request("Bonjour.", "fr", "en"),
            request("Merci.", "fr", "ko"),
            request("Au revoir.", "fr", "ja"),
        ]
    );
    let languages: Vec<_> = out
        .events
        .iter()
        .filter_map(|e| match e {
            SubtitleEvent::Chunk { language, .. } => Some(language.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(languages, ["en", "ko", "ja"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_window_takes_its_target_as_the_users_language() {
    let target = WindowTarget::default();
    // The configured partner language is English too: the conversation
    // runs against Japanese then.
    target.set(Some("en".into()));
    let out = talk_in(
        target,
        Mode::FACE_TO_FACE,
        |_| {},
        vec![
            (Some("ja"), "駅はどこですか。"),
            (Some("en"), "Over there."),
        ],
        |_, _| {},
    )
    .await;
    assert_eq!(
        out.requests,
        [
            request("駅はどこですか。", "ja", "en"),
            request("Over there.", "en", "ja"),
        ]
    );
    let speakers: Vec<_> = out.lines().iter().map(|(s, ..)| *s).collect();
    assert_eq!(speakers, [Some(Speaker::Partner), Some(Speaker::Own)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_target_ends_the_open_sentence_in_the_old_one() {
    let target = WindowTarget::default();
    let chosen = target.clone();
    let out = talk_in(
        target,
        Mode::default(),
        |s| {
            s.subtitle.source_language = "en".into();
            s.subtitle.realtime_correction = true;
            s.subtitle.batch_correction = true;
        },
        // One sentence over two chunks, the target switched between.
        vec![(None, "The station"), (None, "is over there.")],
        move |n, _| {
            if n == 0 {
                chosen.set(Some("ko".into()));
            }
        },
    )
    .await;
    // No correction joins the two halves across the two languages.
    assert!(out
        .corrections()
        .iter()
        .all(|(replaces, ..)| replaces.len() == 1));
    assert_eq!(out.requests[1], request("is over there.", "en", "ko"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_video_call_capture_knows_its_speaker_without_language_detection() {
    let partner = Mode::Conversation {
        speaker: Some(Speaker::Partner),
    };
    let out = talk(
        partner,
        |s| s.subtitle.conversation_language = "zh-Hans".into(),
        // Misdecoded as the user's language: the capture still tells.
        vec![(Some("ja"), "车站在哪里？")],
        |_, _| {},
    )
    .await;
    assert_eq!(
        out.asked,
        [Asked {
            hint: Some("zh".into()),
            candidates: Vec::new(),
        }]
    );
    assert_eq!(out.requests, [request("车站在哪里？", "zh-Hans", "ja")]);
    assert_eq!(out.lines()[0].0, Some(Speaker::Partner));

    let own = Mode::Conversation {
        speaker: Some(Speaker::Own),
    };
    let out = talk(
        own,
        |s| s.subtitle.target_language = "ja-easy".into(),
        vec![(Some("en"), "駅はどこですか。")],
        |_, _| {},
    )
    .await;
    assert_eq!(out.asked[0].hint.as_deref(), Some("ja"));
    assert_eq!(out.requests, [request("駅はどこですか。", "ja", "en")]);
    assert_eq!(out.lines()[0].0, Some(Speaker::Own));
}
