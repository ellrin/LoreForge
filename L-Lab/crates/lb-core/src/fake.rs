//! Deterministic synthetic data & fake backends for offline tests and `--mock` mode.
//! Uses neutral synthetic entities only (`ellrin`, synthetic imaging benchmark).

use crate::jobs::{JobSpec, JobStatus};
use crate::store::{LabStore, Result as StoreResult};
use crate::traits::{AgentBackend, HostBackend};
use crate::types::*;
use crate::upload::{
    scan_local_paths, OverwritePolicy, TransferMode, UploadJob, UploadPreflight, UploadProgress,
};
use async_trait::async_trait;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub fn sample_hosts() -> Vec<HostConfig> {
    vec![
        HostConfig {
            id: "mac-local".into(),
            name: "這台 Mac".into(),
            kind: HostKind::LocalMac,
            address: String::new(),
            port: 22,
            user: "ellrin".into(),
            ssh_key_path: "~/.ssh/id_ed25519_lorelab".into(),
            jump_host: String::new(),
            work_root: "~".into(),
            note: "本機寫碼、小樣本測試與 Apple Silicon 推論".into(),
        },
        HostConfig {
            id: "gpu-01".into(),
            name: "主力訓練伺服器".into(),
            kind: HostKind::GpuServer,
            address: "gpu-01.example.local".into(),
            port: 22,
            user: "ellrin".into(),
            ssh_key_path: "~/.ssh/id_ed25519_lorelab".into(),
            jump_host: String::new(),
            work_root: "~".into(),
            note: "雙卡高速 NVMe 訓練主機".into(),
        },
        HostConfig {
            id: "nas-01".into(),
            name: "研究資料 NAS".into(),
            kind: HostKind::Nas,
            address: "nas.example.local".into(),
            port: 22,
            user: "ellrin".into(),
            ssh_key_path: "~/.ssh/id_ed25519_lorelab".into(),
            jump_host: String::new(),
            work_root: "/volume1/research".into(),
            note: "大容量永久主檔倉儲（慢速唯讀保護）".into(),
        },
    ]
}

pub fn sample_datasets() -> (Vec<Dataset>, Vec<DatasetLocation>) {
    let datasets = vec![
        Dataset {
            id: "ds_img_bench".into(),
            name: "合成影像基準集".into(),
            summary: "多尺度 2D 標註基準資料集，含標準五折切分清單。".into(),
            domain: "影像分割".into(),
            version: "v2.1".into(),
            default_env_var: "DATA_SEG_BENCH".into(),
            tags: vec!["影像".into(), "基準".into()],
        },
        Dataset {
            id: "ds_ext_val".into(),
            name: "外部泛化測試集".into(),
            summary: "不同掃描條件的獨立外部驗證集，僅用於最終泛化評測。".into(),
            domain: "外部驗證".into(),
            version: "v1.0".into(),
            default_env_var: "DATA_EXT_VAL".into(),
            tags: vec!["外部驗證".into()],
        },
    ];

    let locations = vec![
        DatasetLocation {
            id: "loc_nas_img".into(),
            dataset_id: "ds_img_bench".into(),
            host_id: "nas-01".into(),
            path: "/volume1/research/datasets/seg_bench_v2".into(),
            role: LocationRole::Archive,
            file_count: Some(12480),
            bytes: Some(48_200_000_000),
            fingerprint: "sha256:9a4e2c11".into(),
            verified_at: Some("2026-12-21T09:10:00Z".into()),
            status: LocationStatus::Verified,
            protected: true,
        },
        DatasetLocation {
            id: "loc_gpu_img".into(),
            dataset_id: "ds_img_bench".into(),
            host_id: "gpu-01".into(),
            path: "/fastdata/cache/seg_bench_v2".into(),
            role: LocationRole::HotCache,
            file_count: Some(12480),
            bytes: Some(48_200_000_000),
            fingerprint: "sha256:9a4e2c11".into(),
            verified_at: Some("2026-12-21T09:12:00Z".into()),
            status: LocationStatus::Verified,
            protected: false,
        },
        DatasetLocation {
            id: "loc_mac_img".into(),
            dataset_id: "ds_img_bench".into(),
            host_id: "mac-local".into(),
            path: "~/Datasets/seg_bench_sample".into(),
            role: LocationRole::DevSubset,
            file_count: Some(120),
            bytes: Some(520_000_000),
            fingerprint: "sha256:3b10f822".into(),
            verified_at: Some("2026-12-21T09:15:00Z".into()),
            status: LocationStatus::Verified,
            protected: false,
        },
        DatasetLocation {
            id: "loc_nas_ext".into(),
            dataset_id: "ds_ext_val".into(),
            host_id: "nas-01".into(),
            path: "/volume1/research/datasets/ext_val_v1".into(),
            role: LocationRole::Archive,
            file_count: Some(3600),
            bytes: Some(16_400_000_000),
            fingerprint: "sha256:7d12aa09".into(),
            verified_at: Some("2026-12-20T18:30:00Z".into()),
            status: LocationStatus::Verified,
            protected: true,
        },
    ];

    (datasets, locations)
}

fn sample_blocks() -> Vec<Block> {
    let mut all = default_blocks();
    let said: [(&str, &str); 9] = [
        ("內容", "合成影像與標註，細長目標佔三成"),
        ("切分", "訓練 70%、驗證 10%、測試 20%"),
        ("模型", "U-Net，加上多尺度跳層注意力"),
        ("訓練", "100 epoch，餘弦學習率，三組種子"),
        ("方程式", r"\mathcal{L} = \mathcal{L}_{Dice} + \lambda\,\mathcal{L}_{boundary},\quad \lambda = 0.3"),
        ("主要", "Dice（%），越高越好"),
        ("統計", "三次重複，95% CI，配對檢定"),
        ("test內容", "外部中心的影像，訓練時沒看過"),
        ("test數量", "3,600 張"),
    ];
    for b in &mut all {
        for f in &mut b.fields {
            let key = if b.kind == "test" { format!("test{}", f.label) } else { f.label.clone() };
            f.value = said.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).into()).unwrap_or_default();
        }
    }
    all.push(Block { id: "fail".into(), kind: "custom".into(), title: "失敗案例".into(), state: "draft".into(), fields: vec![BlockField { label: "交叉處".into(), value: "兩條細線交叉時會斷開".into(), ..Default::default() }, BlockField { label: "低對比".into(), value: "邊界被當成背景".into(), ..Default::default() }], ..Default::default() });
    all
}

fn sample_steps() -> Vec<TimelineRecord> {
    [("2026-10-18", "原始檔移到 NAS", "伺服器空間不夠", "data", "author"), ("2026-10-30", "影像縮成 512", "", "data", "agy"), ("2026-11-12", "強度重新正規化", "兩批影像的亮度範圍不同，混用會學歪", "data", "agy"), ("2026-11-26", "刪掉 186 張", "標註和影像對不上", "data", "claude"), ("2026-12-09", "主要指標從 IoU 改成 Dice", "細長目標的 IoU 太跳，看不出差別", "metrics", "codex")]
        .iter()
        .enumerate()
        .map(|(i, (at, what, why, about, by))| TimelineRecord { step: i + 1, what: (*what).into(), why: (*why).into(), at: format!("{at}T09:00:00Z"), about: (*about).into(), by: (*by).into(), ..Default::default() })
        .collect()
}

pub fn sample_study_bundle() -> StudyBundle {
    let mut bindings = BTreeMap::new();
    bindings.insert("train_set".into(), "ds_img_bench".into());
    bindings.insert("ext_val".into(), "ds_ext_val".into());

    let mk_run = |id: &str,
                  exp_id: &str,
                  seed: u64,
                  sha: &str,
                  dice: f64,
                  hd95: f64,
                  ms: f64,
                  curve: &[(u64, f64, f64)]| {
        let mut final_metrics = BTreeMap::new();
        final_metrics.insert("Dice".into(), dice);
        final_metrics.insert("HD95".into(), hd95);
        final_metrics.insert("Latency".into(), ms);
        let seed_shift: f64 = match seed {
            43 => -0.95,
            44 => 0.95,
            _ => 0.0,
        };
        let history = curve
            .iter()
            .map(|&(ep, loss, score)| {
                let mut m = BTreeMap::new();
                let s = (score + seed_shift * (0.6 + 0.4 * (ep as f64 / 100.0))).clamp(0.0, 100.0);
                m.insert("loss".into(), loss);
                m.insert("Dice".into(), (s * 100.0).round() / 100.0);
                MetricPoint {
                    step: ep,
                    label: format!("Ep {ep}"),
                    values: m,
                }
            })
            .collect();
        RunRecord {
            id: id.into(),
            exp_id: exp_id.into(),
            seed,
            host_id: "gpu-01".into(),
            gpu_ids: "0".into(),
            command: format!("python train.py --exp {exp_id} --seed {seed}"),
            cwd: String::new(),
            git_sha: sha.into(),
            git_dirty: false,
            config: if exp_id == "E2" {
                BTreeMap::from([
                    ("model".into(), serde_json::json!("unet_multiscale")),
                    ("boundary_weight".into(), serde_json::json!(0.3)),
                    ("skip_attention".into(), serde_json::json!(true)),
                    ("lr".into(), serde_json::json!(1e-4)),
                    ("batch_size".into(), serde_json::json!(16)),
                    ("epochs".into(), serde_json::json!(100)),
                ])
            } else {
                BTreeMap::from([
                    ("model".into(), serde_json::json!("unet_base")),
                    ("boundary_weight".into(), serde_json::json!(0.0)),
                    ("lr".into(), serde_json::json!(1e-4)),
                    ("batch_size".into(), serde_json::json!(16)),
                    ("epochs".into(), serde_json::json!(100)),
                ])
            },
            dataset_fingerprints: BTreeMap::from([("train_set".into(), "sha256:9a4e2c11".into())]),
            tmux_session: Some(format!("lab-{exp_id}-s{seed}")),
            started_at: "2026-12-20T14:00:00Z".into(),
            ended_at: Some("2026-12-20T16:18:00Z".into()),
            status: RunStatus::Done,
            metrics_history: history,
            final_metrics,
            checkpoint_path: Some(format!("/fastdata/runs/{exp_id}/seed{seed}/best.pt")),
            log_excerpt: format!("[done] {exp_id} seed={seed} best_dice={dice:.2}% hd95={hd95:.2}mm"),
            anomaly: None,
        }
    };

    let e1_curve = [
        (10, 0.58, 72.4),
        (25, 0.41, 78.1),
        (50, 0.29, 81.6),
        (75, 0.24, 83.2),
        (100, 0.21, 84.1),
    ];
    let e2_curve = [
        (10, 0.52, 75.8),
        (25, 0.35, 81.4),
        (50, 0.24, 84.9),
        (75, 0.19, 86.2),
        (100, 0.16, 86.9),
    ];

    let experiments = vec![
        Experiment {
            id: "E1".into(),
            title: "標準 U-Net 基準模型".into(),
            change: "基準設定（Cross-Entropy + Dice）".into(),
            purpose: "建立可重現的五折基準表現".into(),
            purpose_sure: true,
            mode: None,
            parent_id: None,
            primary_metric: "Dice".into(),
            primary_unit: "%".into(),
            decimals: 2,
            higher_is_better: true,
            status: RunStatus::Done,
            runs: vec![
                mk_run("run_e1_s42", "E1", 42, "a1b2c3d", 84.10, 6.42, 18.4, &e1_curve),
                mk_run("run_e1_s43", "E1", 43, "a1b2c3d", 83.80, 6.65, 18.5, &e1_curve),
                mk_run("run_e1_s44", "E1", 44, "a1b2c3d", 84.40, 6.28, 18.3, &e1_curve),
            ],
            manual_result: None,
        },
        Experiment {
            id: "E2".into(),
            title: "加入邊界加權損失與多尺度融合".into(),
            change: "新增 Boundary Loss（λ=0.3）＋ 跳層注意力".into(),
            purpose: "驗證細長邊界區域的分割精準度提升".into(),
            purpose_sure: true,
            mode: None,
            parent_id: Some("E1".into()),
            primary_metric: "Dice".into(),
            primary_unit: "%".into(),
            decimals: 2,
            higher_is_better: true,
            status: RunStatus::Done,
            runs: vec![
                mk_run("run_e2_s42", "E2", 42, "d4e5f6a", 86.90, 4.91, 20.1, &e2_curve),
                mk_run("run_e2_s43", "E2", 43, "d4e5f6a", 86.50, 5.12, 20.2, &e2_curve),
                mk_run("run_e2_s44", "E2", 44, "d4e5f6a", 87.20, 4.78, 20.0, &e2_curve),
            ],
            manual_result: None,
        },
        Experiment {
            id: "E3".into(),
            title: "外部泛化資料集零微調評測".into(),
            change: "固定 E2 權重於外部資料集推論".into(),
            purpose: "檢驗跨裝置條件下的模型穩健度".into(),
            purpose_sure: true,
            mode: None,
            parent_id: Some("E2".into()),
            primary_metric: "Dice".into(),
            primary_unit: "%".into(),
            decimals: 2,
            higher_is_better: true,
            status: RunStatus::Planned,
            runs: vec![],
            manual_result: None,
        },
    ];

    StudyBundle {
        study: Study {
            id: "study_seg_bench".into(),
            name: "多尺度邊界分割研究".into(),
            summary: "比較標準基準模型與邊界加權多尺度架構在基準資料集的分割精度與邊界誤差，外部泛化組待補。".into(),
            created_at: "2026-12-18T10:00:00Z".into(),
            updated_at: "2026-12-21T09:20:00Z".into(),
            chron_project_id: None,
            paper_name: Some("seg-boundary-draft".into()),
            repo_url: Some("git@github.com:ellrin/seg-bench.git".into()),
            repo_branch: Some("exp/boundary-loss".into()),
            default_host_id: Some("gpu-01".into()),
            work_dir: Some("/workspace/ellrin/seg-bench".into()),
            dataset_bindings: bindings,
            chron_auto_sync: true,
        },
        plans: vec![PlanVersion {
            version: 2,
            created_at: "2026-12-20T11:30:00Z".into(),
            title: "邊界加權與多尺度消融計畫 v2".into(),
            hypothesis: "在細小目標邊緣加入距離加權損失，可在推論延遲增加小於 2 ms 的前提下，顯著降低 HD95 並提升 Dice。".into(),
            variables: vec![
                "固定 3 組隨機種子（42, 43, 44）與相同五折切分".into(),
                "比較基準 U-Net（E1）與邊界加權＋多尺度融合（E2）".into(),
                "最後將外部泛化測試集由 NAS 快取至主力訓練伺服器執行 E3".into(),
            ],
            metrics_plan: vec!["Dice (%)".into(), "HD95 (mm)".into(), "Latency (ms)".into()],
            markdown: "# 多尺度邊界分割研究 · 計畫 v2\n\n## 研究假說\n細長目標在標準 Dice 損失下權重不足，導入 Boundary Loss（λ=0.3）可降低邊界極端誤差。\n\n## 預計對照組\n- **E1**：標準 U-Net 基準\n- **E2**：Boundary Loss + 跳層注意力\n- **E3**：外部泛化零微調（待 NAS 同步資料後執行）\n".into(),
            synced_hosts: vec!["gpu-01".into()],
        }],
        experiments,
        timeline: sample_steps().into_iter().chain([
            TimelineRecord {
                step: 6,
                what: "建立 E1 三組種子基準訓練".into(),
                observed: "平均 Dice 84.10 ± 0.30%，但細小邊緣 HD95 達 6.45 mm".into(),
                changed: "引入 Boundary Loss (λ=0.3) 並加上多尺度跳層注意力".into(),
                exp_id: Some("E1".into()),
                at: "2026-12-20T09:00:00Z".into(),
                about: "experiments".into(),
                why: "先有可以比的基準".into(),
                by: "codex".into(),
                ..Default::default()
            },
            TimelineRecord {
                step: 7,
                what: "執行 E2 同種子配對實驗".into(),
                observed: "Dice 提升至 86.87 ± 0.35% (+2.77%, p < 0.01)，HD95 降至 4.94 mm".into(),
                changed: "排程將外部泛化集由 NAS 同步至伺服器執行 E3".into(),
                exp_id: Some("E2".into()),
                at: "2026-12-21T09:00:00Z".into(),
                about: "experiments".into(),
                why: "同一組種子才比得出差別".into(),
                by: "codex".into(),
                ..Default::default()
            },
        ]).collect(),
        thoughts: vec![
            ThoughtRecord {
                id: "th_1".into(),
                created_at: "2026-12-20T17:00:00Z".into(),
                text: "三組種子都穩定提升超過 2.7%，且推論延遲僅增加 1.7 ms，已達論文主表門檻。".into(),
                about: vec!["E1".into(), "E2".into()],
                author: "author".into(),
            },
            ThoughtRecord {
                id: "th_2".into(),
                created_at: "2026-12-21T08:40:00Z".into(),
                text: "E3 需先從 NAS 同步外部驗證集至主力訓練伺服器，再鎖定同個 commit 執行評測。".into(),
                about: vec!["E3".into(), "T7".into()],
                author: "author".into(),
            },
        ],
        blocks: sample_blocks(),
        tables: vec![TableSpec {
            id: "tbl_main".into(),
            caption: "Quantitative segmentation comparison on the benchmark dataset".into(),
            note: "Mean ± SD across 3 fixed seeds (42, 43, 44). E3 pending external cache sync.".into(),
            exp_ids: vec!["E1".into(), "E2".into(), "E3".into()],
            metric_columns: vec![
                MetricColumnSpec {
                    header: "Dice".into(),
                    metric_key: "Dice".into(),
                    unit: "%".into(),
                    decimals: 2,
                    show_sd: true,
                },
                MetricColumnSpec {
                    header: "HD95".into(),
                    metric_key: "HD95".into(),
                    unit: "mm".into(),
                    decimals: 2,
                    show_sd: true,
                },
                MetricColumnSpec {
                    header: "Latency".into(),
                    metric_key: "Latency".into(),
                    unit: "ms".into(),
                    decimals: 1,
                    show_sd: false,
                },
            ],
        }],
    }
}

pub fn seed_demo_store(store: &LabStore) -> StoreResult<()> {
    store.save_hosts(&sample_hosts())?;
    let (datasets, locations) = sample_datasets();
    store.save_datasets(&datasets)?;
    store.save_locations(&locations)?;
    store.save_study(&sample_study_bundle())?;
    Ok(())
}

// ───────────────────────────── Fake Backends ─────────────────────────────

pub struct FakeHostBackend {
    files: Mutex<BTreeMap<String, String>>,
    keys: Mutex<Vec<SshKeyInfo>>,
    /// Jobs that were started: a test changes how one is.
    pub jobs: Mutex<BTreeMap<String, (JobSpec, JobStatus)>>,
    /// The host does not answer: every job call is this error.
    pub unreachable: Mutex<Option<String>>,
    /// The connection drops as a job starts: it starts, and the host is unreachable from then on.
    pub cut_at_start: Mutex<bool>,
    /// Synthetic upload error returned immediately by `run_upload` (for failure/auto-pause tests).
    pub upload_fail: Mutex<Option<String>>,
    /// Artificial per-step delay in ms during `run_upload` (for cancel & concurrency=1 tests).
    pub upload_delay_ms: Mutex<u64>,
    /// Recorded `UploadJob::id`s executed by `run_upload` in order.
    pub upload_runs: Mutex<Vec<String>>,
    /// Synthetic remote free bytes for `preflight_upload` (defaults to 500 GiB).
    pub upload_remote_free_bytes: Mutex<Option<u64>>,
    /// Synthetic conflicting top-level names for `preflight_upload`.
    pub upload_conflicts: Mutex<Vec<String>>,
}

impl Default for FakeHostBackend {
    fn default() -> Self {
        let mut files = BTreeMap::new();
        files.insert(
            "train.py".into(),
            "import os\nfrom pathlib import Path\n\nDATA_ROOT = Path(os.environ.get('DATA_SEG_BENCH', './data'))\n\ndef main():\n    print(f'Loading dataset from {DATA_ROOT}')\n    # Boundary-weighted loss (lambda=0.3)\n    for epoch in range(1, 101):\n        pass\n\nif __name__ == '__main__':\n    main()\n".into(),
        );
        files.insert(
            "configs/e3_ext_val.yaml".into(),
            "experiment: E3\ncheckpoint: runs/E2/best.pt\ndataset_env: DATA_EXT_VAL\nmode: zero_shot_eval\nmetrics: [Dice, HD95, Latency]\nseeds: [42, 43, 44]\n".into(),
        );
        files.insert(
            "configs/e2_boundary.yaml".into(),
            "model: unet_multiscale\nloss:\n  dice_weight: 1.0\n  boundary_weight: 0.3\noptimizer:\n  lr: 0.0001\n  batch_size: 16\nseeds: [42, 43, 44]\n".into(),
        );
        files.insert(
            "eval_metrics.py".into(),
            "# Deterministic metric evaluator (Dice, HD95, Latency)\nimport json\n\ndef save_eval(out_path, dice, hd95, latency_ms):\n    with open(out_path, 'w') as f:\n        json.dump({'Dice': dice, 'HD95': hd95, 'Latency': latency_ms}, f, indent=2)\n".into(),
        );
        files.insert(
            "L-LAB-NOTES.md".into(),
            "# 多尺度邊界分割研究 · 筆記 v2\n\n- 基準組 E1：標準 U-Net\n- 改進組 E2：Boundary Loss (λ=0.3) + 跳層注意力\n- 待補組 E3：外部泛化測試\n".into(),
        );
        let keys = vec![SshKeyInfo {
            name: "id_ed25519_lorelab".into(),
            public_path: "~/.ssh/id_ed25519_lorelab.pub".into(),
            private_path: "~/.ssh/id_ed25519_lorelab".into(),
            algorithm: "ED25519".into(),
            fingerprint: "SHA256:DemoFingerprint9a4e2c11ellrin".into(),
            public_key_line: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIDemoKeyForOfflineTestingOnly ellrin@lorelab".into(),
        }];
        Self {
            files: Mutex::new(files),
            keys: Mutex::new(keys),
            jobs: Default::default(),
            unreachable: Default::default(),
            cut_at_start: Default::default(),
            upload_fail: Default::default(),
            upload_delay_ms: Default::default(),
            upload_runs: Default::default(),
            upload_remote_free_bytes: Mutex::new(Some(500 * 1024 * 1024 * 1024)),
            upload_conflicts: Default::default(),
        }
    }
}

#[async_trait]
impl HostBackend for FakeHostBackend {
    async fn probe_metrics(&self, host: &HostConfig) -> HostMetrics {
        let now = chrono::Utc::now().to_rfc3339();
        match host.kind {
            HostKind::LocalMac => HostMetrics {
                host_id: host.id.clone(),
                online: true,
                checked_at: now,
                cpu_pct: Some(24.0),
                ram_used_gb: Some(18.4),
                ram_total_gb: Some(64.0),
                disk_used_gb: Some(412.0),
                disk_total_gb: Some(1000.0),
                disk_mount: "/".into(),
                gpus: vec![GpuStat {
                    index: 0,
                    name: "Apple Silicon（統一記憶體）".into(),
                    util_pct: 12.0,
                    vram_used_gb: 6.2,
                    vram_total_gb: 48.0,
                    temp_c: None,
                }],
                active_tmux: vec!["local-dev".into()],
                error: None,
            },
            HostKind::GpuServer => HostMetrics {
                host_id: host.id.clone(),
                online: true,
                checked_at: now,
                cpu_pct: Some(38.0),
                ram_used_gb: Some(46.0),
                ram_total_gb: Some(128.0),
                disk_used_gb: Some(640.0),
                disk_total_gb: Some(2000.0),
                disk_mount: "/fastdata".into(),
                gpus: vec![
                    GpuStat {
                        index: 0,
                        name: "GPU 0 · NVIDIA RTX 4090".into(),
                        util_pct: 84.0,
                        vram_used_gb: 19.2,
                        vram_total_gb: 24.0,
                        temp_c: Some(67.0),
                    },
                    GpuStat {
                        index: 1,
                        name: "GPU 1 · NVIDIA RTX 4090".into(),
                        util_pct: 6.0,
                        vram_used_gb: 1.4,
                        vram_total_gb: 24.0,
                        temp_c: Some(38.0),
                    },
                ],
                active_tmux: vec!["eval-prep".into(), "tensorboard".into()],
                error: None,
            },
            HostKind::Nas => HostMetrics {
                host_id: host.id.clone(),
                online: true,
                checked_at: now,
                cpu_pct: Some(9.0),
                ram_used_gb: Some(4.2),
                ram_total_gb: Some(32.0),
                disk_used_gb: Some(14200.0),
                disk_total_gb: Some(32000.0),
                disk_mount: "/volume1".into(),
                gpus: vec![],
                active_tmux: vec![],
                error: None,
            },
        }
    }

    async fn diagnose_host(&self, host: &HostConfig) -> DiagnosticReport {
        let steps = match host.kind {
            HostKind::LocalMac => vec![
                DiagnosticStep { id: "mps".into(), label: "本機晶片".into(), ok: true, detail: "Apple Silicon MPS".into(), fix_hint: None },
                DiagnosticStep { id: "fs".into(), label: "工作目錄".into(), ok: true, detail: host.work_root.clone(), fix_hint: None },
                DiagnosticStep { id: "git".into(), label: "版本控制".into(), ok: true, detail: "git 2.47".into(), fix_hint: None },
                DiagnosticStep { id: "tmux".into(), label: "tmux 常駐".into(), ok: true, detail: "tmux 3.4".into(), fix_hint: None },
                DiagnosticStep { id: "py".into(), label: "Python 環境".into(), ok: true, detail: "python3 · rsync".into(), fix_hint: None },
            ],
            HostKind::Nas => vec![
                DiagnosticStep { id: "tcp".into(), label: "網路可達".into(), ok: true, detail: format!("{}:{} · 6 ms", host.address, host.port), fix_hint: None },
                DiagnosticStep { id: "ssh".into(), label: "SSH 金鑰".into(), ok: true, detail: "ed25519 免密通過".into(), fix_hint: None },
                DiagnosticStep { id: "ro".into(), label: "唯讀掛載".into(), ok: true, detail: host.work_root.clone(), fix_hint: None },
                DiagnosticStep { id: "rsync".into(), label: "傳輸工具".into(), ok: true, detail: "rsync 3.2 可用".into(), fix_hint: None },
                DiagnosticStep { id: "disk".into(), label: "儲存健康".into(), ok: true, detail: "餘 17.8 TB · 正常".into(), fix_hint: None },
            ],
            HostKind::GpuServer => vec![
                DiagnosticStep { id: "tcp".into(), label: "網路可達".into(), ok: true, detail: format!("{}:{} · 12 ms", host.address, host.port), fix_hint: None },
                DiagnosticStep { id: "ssh".into(), label: "SSH 金鑰".into(), ok: true, detail: "ed25519 免密通過".into(), fix_hint: None },
                DiagnosticStep { id: "fs".into(), label: "工作目錄".into(), ok: true, detail: host.work_root.clone(), fix_hint: None },
                DiagnosticStep { id: "tmux".into(), label: "tmux 常駐".into(), ok: true, detail: "tmux 3.4 · 斷網續跑".into(), fix_hint: None },
                DiagnosticStep { id: "tools".into(), label: "訓練工具".into(), ok: true, detail: "git · rsync · python3 · nvidia-smi".into(), fix_hint: None },
            ],
        };
        DiagnosticReport {
            host_id: host.id.clone(),
            all_ok: true,
            checked_at: chrono::Utc::now().to_rfc3339(),
            steps,
        }
    }

    async fn list_ssh_keys(&self) -> Result<Vec<SshKeyInfo>, String> {
        Ok(self.keys.lock().unwrap().clone())
    }

    async fn generate_ssh_key(&self, name: &str, comment: &str) -> Result<SshKeyInfo, String> {
        let info = SshKeyInfo {
            name: name.into(),
            public_path: format!("~/.ssh/{name}.pub"),
            private_path: format!("~/.ssh/{name}"),
            algorithm: "ED25519".into(),
            fingerprint: format!("SHA256:Generated-{name}"),
            public_key_line: format!(
                "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGeneratedDemoKeyFor{name} {comment}"
            ),
        };
        self.keys.lock().unwrap().push(info.clone());
        Ok(info)
    }

    async fn sync_ssh_config(&self, hosts: &[HostConfig]) -> Result<String, String> {
        let count = hosts
            .iter()
            .filter(|h| h.kind != HostKind::LocalMac)
            .count();
        Ok(format!(
            "已更新 ~/.ssh/config.d/lorelab.conf（共 {count} 台遠端主機）"
        ))
    }

    async fn list_dir(&self, _host: &HostConfig, _path: &str) -> Result<Vec<FileEntry>, String> {
        let files = self.files.lock().unwrap();
        Ok(files
            .iter()
            .map(|(p, c)| FileEntry {
                name: p.clone(),
                path: p.clone(),
                is_dir: false,
                size: c.len() as u64,
                modified: Some("2026-12-21 09:20".into()),
            })
            .collect())
    }

    async fn read_file(&self, _host: &HostConfig, path: &str) -> Result<String, String> {
        self.files
            .lock()
            .unwrap()
            .get(path)
            .cloned()
            .ok_or_else(|| format!("找不到檔案：{path}"))
    }

    async fn write_file(
        &self,
        _host: &HostConfig,
        path: &str,
        content: &str,
    ) -> Result<(), String> {
        self.files
            .lock()
            .unwrap()
            .insert(path.to_string(), content.to_string());
        Ok(())
    }

    async fn search_files(
        &self,
        _host: &HostConfig,
        _root: &str,
        query: &str,
    ) -> Result<Vec<SearchHit>, String> {
        let q = query.to_lowercase();
        let files = self.files.lock().unwrap();
        let mut hits = Vec::new();
        for (path, body) in files.iter() {
            for (idx, line) in body.lines().enumerate() {
                if line.to_lowercase().contains(&q) {
                    hits.push(SearchHit {
                        path: path.clone(),
                        line: idx + 1,
                        text: line.trim().to_string(),
                    });
                }
            }
        }
        Ok(hits)
    }

    async fn git_status(&self, _host: &HostConfig, _repo_dir: &str) -> Result<GitStatusReport, String> {
        Ok(GitStatusReport {
            is_repo: true,
            branch: "exp/boundary-loss".into(),
            head_sha: "d4e5f6a".into(),
            dirty: true,
            ahead: 1,
            behind: 0,
            files: vec![
                GitFileStatus {
                    path: "configs/e2_boundary.yaml".into(),
                    code: "M".into(),
                },
                GitFileStatus {
                    path: "eval_metrics.py".into(),
                    code: "?".into(),
                },
            ],
            is_own_repo: true,
            inside_parent_repo: false,
            remote_url: Some("https://github.com/ellrin/seg-bench-private".into()),
            visibility: Some("private".into()),
            guard_error: None,
        })
    }

    async fn git_diff(&self, _host: &HostConfig, _repo_dir: &str) -> Result<String, String> {
        Ok("diff --git a/configs/e2_boundary.yaml b/configs/e2_boundary.yaml\n--- a/configs/e2_boundary.yaml\n+++ b/configs/e2_boundary.yaml\n@@ -2,2 +2,3 @@\n loss:\n   dice_weight: 1.0\n+  boundary_weight: 0.3\n".into())
    }

    async fn git_commit(
        &self,
        _host: &HostConfig,
        _repo_dir: &str,
        message: &str,
    ) -> Result<String, String> {
        Ok(format!("已建立實驗版本快照 commit e7f8a9b：「{message}」"))
    }

    async fn git_push(&self, _host: &HostConfig, _repo_dir: &str) -> Result<String, String> {
        Ok("已推送 exp/boundary-loss 至 GitHub".into())
    }

    async fn exec_command(
        &self,
        host: &HostConfig,
        cwd: Option<&str>,
        command: &str,
    ) -> Result<(i32, String, String), String> {
        let dir = cwd.unwrap_or(&host.work_root);
        let out = match command.trim() {
            "nvidia-smi" => "GPU 0: NVIDIA RTX 4090 | 84% | 19.2 / 24.0 GB | 67°C\nGPU 1: NVIDIA RTX 4090 |  6% |  1.4 / 24.0 GB | 38°C\n".into(),
            "tmux ls" => "lab-E2-s44: 1 windows (attached)\ntensorboard: 1 windows\n".into(),
            "pwd" => format!("{dir}\n"),
            other => format!("[{} @ {}]$ {other}\n執行完成（模擬模式）。\n", host.name, dir),
        };
        Ok((0, out, String::new()))
    }

    async fn verify_dataset_path(
        &self,
        _host: &HostConfig,
        path: &str,
    ) -> Result<(u64, u64, String), String> {
        Ok((3600, 16_400_000_000, format!("sha256:verified-{}", path.len())))
    }

    async fn preview_sync(
        &self,
        dataset_id: &str,
        from: &HostConfig,
        from_path: &str,
        to: &HostConfig,
        to_path: &str,
    ) -> Result<SyncPreview, String> {
        Ok(SyncPreview {
            dataset_id: dataset_id.into(),
            from_host: from.name.clone(),
            to_host: to.name.clone(),
            from_path: from_path.into(),
            to_path: to_path.into(),
            files_to_copy: 3600,
            bytes_to_copy: 16_400_000_000,
            dest_free_bytes: Some(1_360_000_000_000),
            fits: true,
            command_preview: format!(
                "rsync -avh --partial --info=progress2 {from_path}/ {to_path}/"
            ),
            warnings: vec![],
        })
    }

    async fn run_sync(
        &self,
        from: &HostConfig,
        _from_path: &str,
        to: &HostConfig,
        to_path: &str,
    ) -> Result<String, String> {
        Ok(format!(
            "已將 3,600 筆檔案（16.4 GB）從「{}」快取至「{}」的 {}",
            from.name, to.name, to_path
        ))
    }

    async fn start_job(&self, _host: &HostConfig, job: &JobSpec) -> Result<(), String> {
        if let Some(e) = self.unreachable.lock().unwrap().clone() {
            return Err(e);
        }
        if !crate::jobs::valid_id(&job.id) || job.command.trim().is_empty() {
            return Err("工作的編號或指令不對".into());
        }
        let mut jobs = self.jobs.lock().unwrap();
        if jobs.contains_key(&job.id) {
            return Err(format!("已經有工作 {}", job.id));
        }
        let st = JobStatus { started_at: Some("2026-12-01T01:00:00Z".into()), log: "epoch 1\n".into(), ..Default::default() };
        jobs.insert(job.id.clone(), (job.clone(), st));
        if *self.cut_at_start.lock().unwrap() {
            *self.unreachable.lock().unwrap() = Some("連不上".into());
            return Err("連不上".into());
        }
        Ok(())
    }

    async fn job_status(&self, _host: &HostConfig, id: &str, lines: usize) -> Result<JobStatus, String> {
        if let Some(e) = self.unreachable.lock().unwrap().clone() {
            return Err(e);
        }
        let mut st = self.jobs.lock().unwrap().get(id).map(|(_, s)| s.clone()).ok_or_else(|| format!("沒有工作 {id}"))?;
        let all: Vec<&str> = st.log.lines().collect();
        st.log = all[all.len().saturating_sub(lines)..].join("\n");
        Ok(st)
    }

    async fn stop_job(&self, _host: &HostConfig, id: &str) -> Result<(), String> {
        if let Some(e) = self.unreachable.lock().unwrap().clone() {
            return Err(e);
        }
        let mut jobs = self.jobs.lock().unwrap();
        let (_, st) = jobs.get_mut(id).ok_or_else(|| format!("沒有工作 {id}"))?;
        (st.state, st.exit_code) = (crate::jobs::JobState::Failed, Some(130));
        Ok(())
    }

    async fn preflight_upload(
        &self,
        host: &HostConfig,
        local_paths: &[PathBuf],
        remote_dest: &str,
        mode: TransferMode,
        bwlimit_kbps: Option<u32>,
        overwrite: OverwritePolicy,
    ) -> Result<UploadPreflight, String> {
        if let Some(e) = self.unreachable.lock().unwrap().clone() {
            return Err(e);
        }
        let dest = remote_dest.trim();
        if dest.is_empty() {
            return Err("請指定遠端目標資料夾".into());
        }
        let (total_files, total_bytes, has_dir, top_names) = scan_local_paths(local_paths)?;
        let chosen_mode = mode.resolve_mode(total_files, total_bytes, has_dir);
        let remote_free_bytes = *self.upload_remote_free_bytes.lock().unwrap();
        let configured_conflicts = self.upload_conflicts.lock().unwrap().clone();
        let conflicts: Vec<String> = top_names
            .into_iter()
            .filter(|n| configured_conflicts.iter().any(|c| c == n))
            .collect();
        let fits = remote_free_bytes.map_or(true, |free| free >= total_bytes);
        let mut warnings = Vec::new();
        if remote_free_bytes.is_none() {
            warnings.push("無法偵測遠端剩餘磁碟空間，請自行確認容量充足".into());
        } else if !fits {
            warnings.push("遠端磁碟剩餘空間不足，請先釋放空間或更換目標路徑".into());
        }
        if !conflicts.is_empty() {
            match overwrite {
                OverwritePolicy::Skip => {
                    warnings.push(format!("目標目錄已有 {} 個同名項目，將略過不覆蓋", conflicts.len()));
                }
                OverwritePolicy::Overwrite => {
                    warnings.push(format!("目標目錄已有 {} 個同名項目，將會覆蓋原有檔案", conflicts.len()));
                }
            }
        }
        let bw_flag = bwlimit_kbps
            .filter(|&k| k > 0)
            .map(|k| format!(" --bwlimit={k}"))
            .unwrap_or_default();
        let command_preview = match chosen_mode {
            TransferMode::TarStream => format!(
                "tar -czf - ... | ssh {} 'mkdir -p {dest} && tar -xzf - -C {dest}'",
                if host.address.trim().is_empty() { &host.id } else { &host.address }
            ),
            TransferMode::Rsync | TransferMode::Auto => format!(
                "rsync -avh --partial{bw_flag}{} ... {}:{dest}/",
                if overwrite == OverwritePolicy::Skip { " --ignore-existing" } else { "" },
                if host.address.trim().is_empty() { &host.id } else { &host.address }
            ),
        };
        Ok(UploadPreflight {
            local_paths: local_paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            total_files,
            total_bytes,
            chosen_mode,
            remote_dest: dest.to_string(),
            remote_free_bytes,
            conflicts,
            fits,
            command_preview,
            warnings,
        })
    }

    async fn run_upload(
        &self,
        _host: &HostConfig,
        job: &UploadJob,
        cancel: Arc<AtomicBool>,
        on_progress: Arc<dyn Fn(UploadProgress) + Send + Sync>,
    ) -> Result<UploadProgress, String> {
        self.upload_runs.lock().unwrap().push(job.id.clone());
        if let Some(e) = self.unreachable.lock().unwrap().clone() {
            return Err(e);
        }
        if let Some(e) = self.upload_fail.lock().unwrap().clone() {
            return Err(e);
        }
        let files_total = job.progress.files_total.max(job.local_paths.len() as u64);
        let bytes_total = job.progress.bytes_total;
        let delay_ms = *self.upload_delay_ms.lock().unwrap();

        for step in 1..=4u64 {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消上傳".into());
            }
            if delay_ms > 0 {
                // Non-blocking async sleep in short slices so cancel is detected quickly even on single-threaded test runtimes.
                let mut left = delay_ms;
                while left > 0 {
                    let slice = left.min(20);
                    async_sleep(std::time::Duration::from_millis(slice)).await;
                    left -= slice;
                    if cancel.load(Ordering::Relaxed) {
                        return Err("已取消上傳".into());
                    }
                }
            }
            let pct = (step as f64 / 4.0) * 100.0;
            let progress = UploadProgress {
                files_done: (files_total * step) / 4,
                files_total,
                bytes_done: (bytes_total * step) / 4,
                bytes_total,
                pct,
                speed_bps: 10 * 1024 * 1024,
            };
            on_progress(progress);
        }

        if cancel.load(Ordering::Relaxed) {
            return Err("已取消上傳".into());
        }

        Ok(UploadProgress {
            files_done: files_total,
            files_total,
            bytes_done: bytes_total,
            bytes_total,
            pct: 100.0,
            speed_bps: 10 * 1024 * 1024,
        })
    }
}

/// Pure-std non-blocking timer future so `FakeHostBackend::run_upload` never
/// blocks a single-threaded async test runtime when `upload_delay_ms > 0`.
struct AsyncSleep {
    done: Arc<AtomicBool>,
    waker: Arc<Mutex<Option<std::task::Waker>>>,
}

fn async_sleep(dur: std::time::Duration) -> AsyncSleep {
    let done = Arc::new(AtomicBool::new(false));
    let waker: Arc<Mutex<Option<std::task::Waker>>> = Arc::new(Mutex::new(None));
    let d2 = Arc::clone(&done);
    let w2 = Arc::clone(&waker);
    std::thread::spawn(move || {
        std::thread::sleep(dur);
        d2.store(true, Ordering::Release);
        if let Some(w) = w2.lock().unwrap().take() {
            w.wake();
        }
    });
    AsyncSleep { done, waker }
}

impl std::future::Future for AsyncSleep {
    type Output = ();

    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        if self.done.load(Ordering::Acquire) {
            return std::task::Poll::Ready(());
        }
        *self.waker.lock().unwrap() = Some(cx.waker().clone());
        if self.done.load(Ordering::Acquire) {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    }
}

#[derive(Default)]
pub struct FakeAgentBackend;

#[async_trait]
impl AgentBackend for FakeAgentBackend {
    async fn github_status(&self) -> GithubStatus {
        GithubStatus {
            gh_installed: true,
            authenticated: true,
            username: Some("ellrin".into()),
            ssh_ok: true,
            detail: "已透過 GitHub 帳號 ellrin 與 SSH 金鑰完成驗證".into(),
            next_step: None,
        }
    }

    async fn start_github_login(&self) -> LoginGuidance {
        LoginGuidance {
            kind: "github".into(),
            host_id: "mac-local".into(),
            started: true,
            verification_url: Some("https://github.com/login/device".into()),
            device_code: Some("LORE-2026".into()),
            command_preview: "gh auth login --web --git-protocol ssh".into(),
            message: "請複製上方驗證碼並在瀏覽器貼上，完成後按「重新檢查」。".into(),
        }
    }

    async fn list_github_repos(&self) -> Result<Vec<GithubRepoItem>, String> {
        Ok(vec![
            GithubRepoItem {
                full_name: "ellrin/seg-bench".into(),
                description: "多尺度邊界分割研究實驗專案".into(),
                private: true,
                ssh_url: "git@github.com:ellrin/seg-bench.git".into(),
                default_branch: "main".into(),
                updated_at: "2026-12-21".into(),
            },
            GithubRepoItem {
                full_name: "ellrin/eval-toolkit".into(),
                description: "確定性統計評測與表格腳本".into(),
                private: false,
                ssh_url: "git@github.com:ellrin/eval-toolkit.git".into(),
                default_branch: "main".into(),
                updated_at: "2026-12-18".into(),
            },
        ])
    }

    async fn clone_github_repo(
        &self,
        host: &HostConfig,
        ssh_url: &str,
        dest_dir: &str,
    ) -> Result<String, String> {
        Ok(format!(
            "已將 {ssh_url} 下載到「{}」的 {dest_dir}",
            host.name
        ))
    }

    async fn detect_agents(&self, host: &HostConfig) -> Vec<AgentStatus> {
        let is_local = host.kind == HostKind::LocalMac;
        let scope = if is_local { "本機" } else { "遠端" };
        vec![
            AgentStatus {
                kind: AgentKind::Agy,
                name: "Antigravity".into(),
                host_id: host.id.clone(),
                installed: true,
                version: Some("1.4.0".into()),
                logged_in: true,
                account_hint: Some(format!("{scope}訂閱")),
                models: vec!["gemini-neon-high".into(), "gemini-carbon-med".into()],
                binary_path: Some("~/.local/bin/agy".into()),
                detail: "跨檔規劃 · 自動排錯".into(),
                install_hint: None,
                login_hint: None,
            },
            AgentStatus {
                kind: AgentKind::Codex,
                name: "Codex".into(),
                host_id: host.id.clone(),
                installed: true,
                version: Some("0.42.0".into()),
                logged_in: true,
                account_hint: Some(format!("{scope} CLI")),
                models: vec!["gpt-5-codex".into()],
                binary_path: Some("/opt/homebrew/bin/codex".into()),
                detail: "快速重構 · 沙箱審查".into(),
                install_hint: None,
                login_hint: None,
            },
            AgentStatus {
                kind: AgentKind::Claude,
                name: "Claude Code".into(),
                host_id: host.id.clone(),
                installed: true,
                version: Some("2.1.0".into()),
                logged_in: true,
                account_hint: Some(format!("{scope}授權")),
                models: vec!["claude-sonnet".into(), "claude-opus".into()],
                binary_path: Some("/usr/local/bin/claude".into()),
                detail: "深度理解 · 架構修改".into(),
                install_hint: None,
                login_hint: None,
            },
        ]
    }

    async fn start_agent_login(&self, host: &HostConfig, kind: AgentKind) -> LoginGuidance {
        let remote_note = if host.kind == HostKind::LocalMac {
            "完成瀏覽器授權後按「重新檢查」即可亮綠燈。"
        } else {
            "遠端無瀏覽器主機：已備妥本機埠轉發引導，請於本機瀏覽器開啟連結完成驗證。"
        };
        LoginGuidance {
            kind: kind.cli_name().into(),
            host_id: host.id.clone(),
            started: true,
            verification_url: Some(format!("https://auth.example.local/{}", kind.cli_name())),
            device_code: Some("LAB-9420".into()),
            command_preview: format!("{} login", kind.cli_name()),
            message: remote_note.into(),
        }
    }

    async fn run_agent(
        &self,
        host: &HostConfig,
        req: &AgentRunRequest,
        _context_bundle: &str,
        injected_labels: Vec<String>,
    ) -> Result<AgentRunResponse, String> {
        Ok(AgentRunResponse {
            session_id: format!("agt_{}", chrono::Utc::now().timestamp()),
            kind: req.kind,
            host_id: host.id.clone(),
            summary: format!(
                "{} 已依要求在「{}」檢視程式碼並提出變更建議，請審查右側差異後再提交實驗快照。",
                req.kind.display_name(),
                host.name
            ),
            injected_context: injected_labels,
            stdout: format!(
                "已載入情境並處理任務：「{}」\n建議修改 configs/e2_boundary.yaml 的邊界權重並補上 E3 外部評測腳本。",
                req.prompt
            ),
            diff_preview: "--- a/configs/e2_boundary.yaml\n+++ b/configs/e2_boundary.yaml\n@@ -1,4 +1,5 @@\n model: unet_multiscale\n loss:\n   dice_weight: 1.0\n   boundary_weight: 0.3\n+  eval_external_env: DATA_EXT_VAL\n".into(),
            changed_files: vec!["configs/e2_boundary.yaml".into()],
            command_preview: format!(
                "{} -p \"...\" (cwd={}, mode={:?})",
                req.kind.cli_name(),
                req.work_dir,
                req.safety_mode
            ),
        })
    }
}
