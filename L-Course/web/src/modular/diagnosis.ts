/** 機房與工廠的實戰：看症狀 → 自己選要查什麼 → 判斷原因 → 動手修。選錯會看到那樣做的後果，不扣分。 */
export interface DiagnosisOption { text: string; ok?: boolean; result: string }
export interface Diagnosis {
  /** 想先查什麼；`key` 是真正指出原因的那一項。 */
  checks: Array<{ label: string; output: string; key?: boolean }>;
  causes: DiagnosisOption[];
  fixes: DiagnosisOption[];
}

export const DIAGNOSES: Record<string, Diagnosis> = {
  "k8s-01-why-k8s-architecture": {
    checks: [
      { label: "看所有節點的狀態", key: true, output: "$ kubectl get nodes\ncontrol-plane   Ready\nworker-01       Ready\nworker-02       NotReady   （最後心跳：7 分鐘前）" },
      { label: "看 worker-02 上有哪些 Pod", output: "$ kubectl get pods -o wide --field-selector spec.nodeName=worker-02\napi-gateway-6c9   Running*   worker-02\n* 節點失聯時，這裡顯示的是最後一次回報的狀態" },
      { label: "看 api-gateway 的程式日誌", output: "$ kubectl logs deploy/api-gateway\nError: dial tcp worker-02:10250: i/o timeout\n拿不到日誌，因為要透過那台節點才讀得到" },
    ],
    causes: [
      { text: "worker-02 的 kubelet 沒有回報心跳", ok: true, result: "對。NotReady 表示控制平面聽不到這台節點，不是應用程式壞了。" },
      { text: "api-gateway 的程式有 bug", result: "如果是程式問題，節點會是 Ready，日誌也讀得到。這裡連日誌都拿不到。" },
      { text: "kube-scheduler 停了", result: "排程器停掉只會讓新 Pod 停在 Pending，不會讓一台節點變成 NotReady。" },
    ],
    fixes: [
      { text: "直接 rollout restart，讓 Pod 重新排程", result: "新 Pod 又被派回 worker-02，卡在 ContainerCreating。排程器不知道你不想用這台。" },
      { text: "先 cordon worker-02，再 rollout restart", ok: true, result: "$ kubectl cordon worker-02\n$ kubectl rollout restart deploy/api-gateway\n新 Pod 全部落在 worker-01，服務恢復。worker-02 可以慢慢查。" },
      { text: "SSH 進 worker-02 手動啟動容器", result: "容器跑起來了，但叢集不知道它存在：沒有 Service 會送流量給它，也沒人替它自癒。" },
    ],
  },
  "k8s-02-yaml-declarative-apply": {
    checks: [
      { label: "比較 YAML 和線上的差異", key: true, output: "$ kubectl diff -f deploy-web.yaml\n- replicas: 3   （線上，昨天手動改的）\n+ replicas: 1   （Git 裡的檔案）" },
      { label: "看線上現在幾個副本", output: "$ kubectl get deploy web\nweb   1/1" },
      { label: "看 Pod 有沒有崩潰", output: "$ kubectl get pods -l app=web\nweb-5d8f   1/1   Running   0 次重啟" },
    ],
    causes: [
      { text: "副本崩潰了，只剩一個", result: "Pod 沒有重啟紀錄，而且 READY 是 1/1：叢集認為本來就該是一個。" },
      { text: "手動改的數字沒寫回 YAML，被下一次 apply 蓋掉", ok: true, result: "對。YAML 才是期望狀態，線上被拉回檔案寫的 1。" },
      { text: "節點資源不足，排不下三個", result: "資源不足會看到 Pending 的 Pod，期望值也還是 3。這裡期望值本身就變成 1。" },
    ],
    fixes: [
      { text: "再下一次 kubectl scale --replicas=3", result: "現在是 3 了。但下次有人 apply 同一份檔案，又會掉回 1。" },
      { text: "把 YAML 改成 3，diff 確認後 apply", ok: true, result: "$ kubectl apply -f deploy-web.yaml\n$ kubectl get deploy web\nweb   3/3\n檔案和線上一致，誰來部署都不會再飄走。" },
      { text: "刪掉 Deployment 重建", result: "服務中斷了幾十秒，重建出來的還是 YAML 裡的 1 個。" },
    ],
  },
  "k8s-03-kubectl-debug-triangle": {
    checks: [
      { label: "看 billing 的狀態", output: "$ kubectl get pods\nbilling-6f8d   0/1   ImagePullBackOff   0 次重啟" },
      { label: "看程式日誌", output: "$ kubectl logs billing-6f8d\nError: container is waiting to start: trying and failing to pull image\n容器還沒跑過，沒有日誌" },
      { label: "看 Events", key: true, output: "$ kubectl describe pod billing-6f8d\nEvents:\n  Failed to pull image \"registry.local/billing:v2.99\": manifest unknown" },
    ],
    causes: [
      { text: "程式啟動就崩潰", result: "崩潰會顯示 CrashLoopBackOff，而且會有重啟次數。這裡是 0 次。" },
      { text: "映像檔版號打錯，倉庫裡沒有 v2.99", ok: true, result: "對。manifest unknown 表示倉庫認得這個名稱，但沒有這個版本。" },
      { text: "倉庫的帳號密碼過期", result: "權限問題會寫 unauthorized 或 denied，不是 manifest unknown。" },
    ],
    fixes: [
      { text: "刪掉 Pod 讓它重建", result: "新 Pod 用同一個版號，一分鐘後又是 ImagePullBackOff。" },
      { text: "把映像檔改回正確的 v2.9", ok: true, result: "$ kubectl set image deploy/billing app=registry.local/billing:v2.9\n$ kubectl logs deploy/billing\n[INFO] Billing service listening on :8080" },
      { text: "調高記憶體上限", result: "容器連映像檔都沒有，給再多記憶體也不會啟動。" },
    ],
  },
  "k8s-04-pod-anatomy": {
    checks: [
      { label: "看這個 Pod 有幾個 IP", key: true, output: "$ kubectl describe pod api-pod\nIP: 10.244.1.14\nContainers: app (:8080)、log-sidecar (:9100)" },
      { label: "看主程式怎麼連 Sidecar", output: "$ kubectl exec api-pod -c app -- env | grep LOG\nLOG_HOST=log-sidecar:9100\n錯誤：lookup log-sidecar: no such host" },
      { label: "看 Sidecar 有沒有在跑", output: "$ kubectl logs api-pod -c log-sidecar\nlistening on 0.0.0.0:9100" },
    ],
    causes: [
      { text: "兩個容器需要各自的 IP", result: "同一個 Pod 永遠只有一個 IP，這正是把它們放在一起的目的。" },
      { text: "把容器名稱當成主機名稱在連", ok: true, result: "對。容器名稱不會進 DNS；同一個 Pod 裡共用網路，用 localhost 就好。" },
      { text: "Sidecar 沒有啟動", result: "日誌顯示它正在 9100 埠等待連線。" },
    ],
    fixes: [
      { text: "替 Sidecar 建一個 Service", result: "連得到了，但流量會繞出去，還可能被送到別的 Pod 的 Sidecar，日誌全混在一起。" },
      { text: "改連 localhost:9100", ok: true, result: "$ kubectl exec api-pod -c app -- curl -s localhost:9100/health\nOK" },
      { text: "把 Sidecar 改到 8080 埠", result: "address already in use：兩個容器共用同一組埠，8080 已經被主程式用了。" },
    ],
  },
  "k8s-05-pod-resources-oom": {
    checks: [
      { label: "看整台節點的記憶體", output: "$ kubectl top node worker-01\nMEMORY   31%（還剩 32 GB）" },
      { label: "看上次為什麼結束", key: true, output: "$ kubectl describe pod worker-ml\nLast State: Terminated\n  Reason: OOMKilled   Exit Code: 137\nLimits: memory 256Mi" },
      { label: "看程式實際用多少", output: "$ kubectl top pod worker-ml\nMEMORY 峰值約 620Mi" },
    ],
    causes: [
      { text: "節點記憶體不夠", result: "節點還有 32 GB。記憶體不足的節點會驅逐 Pod，理由是 Evicted，不是 OOMKilled。" },
      { text: "碰到 Pod 自己的 256Mi 上限", ok: true, result: "對。cgroups 只看這個容器自己的 limit，不管主機還剩多少。" },
      { text: "程式自己呼叫 exit(137)", result: "137 = 128 + 9，表示收到 SIGKILL，是核心動手的。" },
    ],
    fixes: [
      { text: "把 memory limit 拿掉", result: "不會再被砍了，但它萬一洩漏，會把同一台節點上的其他服務一起拖垮。" },
      { text: "limit 調到 300Mi", result: "30 秒變成 35 秒，還是 OOMKilled：峰值是 620Mi。" },
      { text: "requests 512Mi、limits 1Gi", ok: true, result: "$ kubectl get pod worker-ml\nRunning   0 次重啟\n上限高於實測峰值，也留了餘裕。" },
    ],
  },
  "side-docker-isolation": {
    checks: [
      { label: "在容器裡列出程序", output: "$ kubectl exec api-pod -- ps aux\nPID 1  /app/server   （只看得到自己）" },
      { label: "看核心寫下的記憶體上限", key: true, output: "$ cat /sys/fs/cgroup/memory.max\n1073741824   （1 GiB）" },
      { label: "看容器用的核心版本", output: "$ uname -r\n6.8.0   （和主機完全一樣）" },
    ],
    causes: [
      { text: "每個容器都有自己的小型作業系統", result: "核心版本和主機一樣：它們共用同一個核心，不是虛擬機。" },
      { text: "Namespace 擋住視線，cgroups 限制用量", ok: true, result: "對。看不到彼此和搶不到資源，是兩個不同的機制。" },
      { text: "Docker 會輪流讓容器執行", result: "排程的是 Linux 核心；所有容器的程序和一般程序一起排。" },
    ],
    fixes: [
      { text: "只要用了容器，就不必再設資源上限", result: "一個容器開始吃滿 CPU，另外 39 個全部變慢。看不到不等於搶不到。" },
      { text: "替每個容器設好 CPU 和記憶體上限", ok: true, result: "40 個容器各自待在自己的上限內，沒有人能拖垮整台主機。" },
      { text: "一台主機只跑一個容器", result: "很安全，但 40 台機器大多閒著。這正是容器想省下來的。" },
    ],
  },
  "k8s-07-replicaset-healing-scale": {
    checks: [
      { label: "看 ReplicaSet 用什麼數副本", key: true, output: "$ kubectl describe rs checkout-7d9f\nSelector: app=checkout\nReplicas: 3 current / 3 desired\nEvents: Created pod checkout-9k2m" },
      { label: "看新 Pod 的名字", output: "$ kubectl get pods -l app=checkout\ncheckout-7d9f-a1  checkout-7d9f-b2  checkout-9k2m   （名字是隨機的）" },
      { label: "看死掉的 Pod 的日誌", output: "$ kubectl logs checkout-7d9f-c3 --previous\npanic: connection reset by peer" },
    ],
    causes: [
      { text: "kubelet 記得原本的 Pod，把它重開", result: "kubelet 只在原節點重啟容器，不會長出名字不同的新 Pod。" },
      { text: "ReplicaSet 數到標籤 app=checkout 只剩 2 個，補了 1 個", ok: true, result: "對。它不記名字，只看符合標籤的有幾個。" },
      { text: "Service 發現少一個後端，自己建立的", result: "Service 只決定流量送給誰，不會建立 Pod。" },
    ],
    fixes: [
      { text: "尖峰快到了，手動建立一個同標籤的 Pod", result: "ReplicaSet 數到 4 個，比期望的 3 多，立刻砍掉一個。" },
      { text: "把 Deployment 的 replicas 改成 4", ok: true, result: "$ kubectl get deploy checkout\nREADY 4/4\n改期望狀態，讓控制迴圈去補。" },
      { text: "把 ReplicaSet 刪掉重建", result: "Deployment 立刻又建回一個，副本數還是 3，中間還斷了一下。" },
    ],
  },
  "k8s-08-deployment-rolling-update": {
    checks: [
      { label: "看升級進度", key: true, output: "$ kubectl rollout status deploy/store\nWaiting: 1 of 3 new replicas updated…\n新版 v2.1 沒有通過 Readiness Probe" },
      { label: "看線上流量送到哪裡", output: "$ kubectl get endpoints store\n三個位址，全部是 v2.0 的 Pod" },
      { label: "看版本歷史", output: "$ kubectl rollout history deploy/store\n1  v2.0\n2  v2.1" },
    ],
    causes: [
      { text: "線上已經斷了，因為升級做到一半", result: "Endpoints 全部還是 v2.0，使用者感覺不到。" },
      { text: "新版沒就緒，升級停住，舊版還在接流量", ok: true, result: "對。這正是 Readiness Probe 的作用：壞的進不來，好的不會走。" },
      { text: "K8s 自動回滾到 v2.0 了", result: "K8s 只會停下來等，不會自己回滾；歷史裡最新的還是 v2.1。" },
    ],
    fixes: [
      { text: "kubectl rollout undo", ok: true, result: "$ kubectl rollout undo deploy/store\nrolled back\nv2.0  3/3，全程沒有中斷。" },
      { text: "把 Readiness Probe 拿掉，讓升級繼續", result: "升級完成了，而且三個壞掉的 v2.1 開始接流量。現在才真的斷線。" },
      { text: "刪掉所有 Pod 重來", result: "服務中斷，重建出來的還是 v2.1。" },
    ],
  },
  "k8s-10-service-clusterip-endpoints": {
    checks: [
      { label: "看 Service 背後有哪些 Pod", key: true, output: "$ kubectl get endpoints api-svc\napi-svc   <none>" },
      { label: "看 Pod 的標籤", output: "$ kubectl get pods --show-labels\napi-1   Running   app=api-gateway\napi-2   Running   app=api-gateway" },
      { label: "直接連 Pod 的 IP", output: "$ curl 10.244.1.21:8080/health\n200 OK   （程式本身沒問題）" },
    ],
    causes: [
      { text: "Pod 沒有在監聽 8080", result: "直接連 Pod 的 IP 是 200 OK，程式好好的。" },
      { text: "Service 的 selector 和 Pod 的標籤對不上", ok: true, result: "對。Service 找 app=api，Pod 是 app=api-gateway，一個都沒找到。" },
      { text: "CoreDNS 壞了", result: "名稱解析得到 ClusterIP，只是 ClusterIP 背後沒有人。" },
    ],
    fixes: [
      { text: "呼叫端改用 Pod 的 IP", result: "現在通了。下次 Pod 重建換了 IP，又會全部斷掉。" },
      { text: "把 selector 改成 app=api-gateway", ok: true, result: "$ kubectl get endpoints api-svc\n10.244.1.21:8080, 10.244.2.29:8080\n連續 10 次都是 200 OK。" },
      { text: "重啟所有 Pod", result: "重啟後標籤還是 app=api-gateway，Endpoints 還是空的。" },
    ],
  },
  "k8s-12-coredns-microservices": {
    checks: [
      { label: "在 web 裡查 db-svc", key: true, output: "$ kubectl exec -n web deploy/frontend -- nslookup db-svc\nNXDOMAIN   （找的是 db-svc.web.svc.cluster.local）" },
      { label: "看 db-svc 在不在", output: "$ kubectl get svc -n data\ndb-svc   ClusterIP   10.96.44.18" },
      { label: "看 CoreDNS 有沒有在跑", output: "$ kubectl get pods -n kube-system -l k8s-app=kube-dns\ncoredns-1  Running   coredns-2  Running" },
    ],
    causes: [
      { text: "CoreDNS 掛了", result: "它在跑，而且有回答：NXDOMAIN 是「查過了，沒有」。" },
      { text: "短名稱只會在自己的 Namespace 裡找", ok: true, result: "對。前端在 web，資料庫在 data，要把 Namespace 說出來。" },
      { text: "不同 Namespace 之間不能連線", result: "預設可以互連，除非有 NetworkPolicy 擋住。問題在名稱。" },
    ],
    fixes: [
      { text: "把 10.96.44.18 寫進設定檔", result: "通了。直到有一天 Service 被重建，換了 IP。" },
      { text: "改用 db-svc.data.svc.cluster.local", ok: true, result: "$ nslookup db-svc.data.svc.cluster.local\nAddress: 10.96.44.18\n換 IP、換 Pod 都不受影響。" },
      { text: "把資料庫搬到 web Namespace", result: "解析得到了，但權限、配額和其他使用者的設定都要跟著搬。" },
    ],
  },
  "ray-01-operator-cluster": {
    checks: [
      { label: "看 RayCluster 的期望與現況", key: true, output: "$ kubectl get raycluster gpu-pool\nDESIRED WORKERS 4   AVAILABLE WORKERS 3\nHead: Ready" },
      { label: "看 Operator 在做什麼", output: "$ kubectl logs deploy/kuberay-operator\nReconciling gpu-pool: creating worker pod gpu-worker-04" },
      { label: "看 Head 開了哪些埠", output: "6379 GCS   8265 Dashboard   10001 Client   8000 Serve   8080 Metrics" },
    ],
    causes: [
      { text: "Head 掛了，整個叢集停擺", result: "Head 是 Ready，GCS 還在，其他三個 Worker 照常工作。" },
      { text: "少一個 Worker，Operator 正在補", ok: true, result: "對。它比對 RayCluster 寫的 4 個和實際的 3 個，自動補上。" },
      { text: "kube-scheduler 會負責重建 Worker", result: "排程器只替已經存在的 Pod 找節點，不會建立 Pod。" },
    ],
    fixes: [
      { text: "自己手動建立一個 Worker Pod", result: "Operator 也補了一個，你手動建的那個沒有加入 Ray，白白占著一張 GPU。" },
      { text: "等它補齊，用 8265 的 Dashboard 確認", ok: true, result: "gpu-worker-04 加入，AVAILABLE 4/4。中斷的工作由 Ray 重新分派。" },
      { text: "刪掉 RayCluster 重新部署", result: "正在訓練的工作全部中止，從上一個 checkpoint 重來。" },
    ],
  },
  "rob-01-brain-rl-jax": {
    checks: [
      { label: "看模擬器的地板設定", key: true, output: "friction: 0.90（固定）\nmotor_latency: 0 ms\npayload: 0 kg\n4096 個環境，全部一樣" },
      { label: "看訓練曲線", output: "獎勵在第 600 回合後持平\n再訓練 3000 回合沒有進步" },
      { label: "量真實地板的摩擦", output: "磁磚乾：0.62   磁磚濕：0.38" },
    ],
    causes: [
      { text: "訓練得不夠久", result: "獎勵早就持平：在那個世界裡，它已經學到頂了。" },
      { text: "只在一種地板上練過，沒看過會滑的", ok: true, result: "對。真實的摩擦是 0.38 到 0.62，模擬裡永遠是 0.90。" },
      { text: "神經網路太小", result: "模擬裡走得很好，表示容量夠用。換大網路只會把同一個世界背得更熟。" },
    ],
    fixes: [
      { text: "把模擬的摩擦改成 0.62", result: "乾磁磚會走了，一灑水又滑倒。還是只學會一種地板。" },
      { text: "摩擦、延遲、負重都隨機化再訓練", ok: true, result: "$ --friction 0.35..1.15 --latency-ms 8..22\n濕磁磚的存活率從 24% 升到 94%。" },
      { text: "直接在真機上從頭訓練", result: "四天後學會站立，摔壞三條腿。" },
    ],
  },
  "rob-02-brain-fuzzy-pid": {
    checks: [
      { label: "看空手和負重的反應", key: true, output: "空手：0.4 秒到位，不震盪\n負重 2 kg：超調 28%，抖 1.5 秒\nKd 固定 = 4" },
      { label: "看感測器雜訊", output: "編碼器雜訊 0.02°，正常" },
      { label: "把 Kd 固定調高試試", output: "Kd = 12：負重不抖了\n空手要 1.6 秒才到位" },
    ],
    causes: [
      { text: "感測器太吵", result: "雜訊很小，而且空手時完全不抖。" },
      { text: "一組固定的增益，顧不了兩種負載", ok: true, result: "對。調給空手就壓不住負重，調給負重就拖慢空手。" },
      { text: "馬達力氣不夠", result: "力氣不夠會到不了目標；這裡是衝過頭。" },
    ],
    fixes: [
      { text: "誤差小於 0.1 就切換到高 Kd", result: "剛好在 0.1 附近時，增益來回跳動，馬達發出喀喀聲。" },
      { text: "依誤差和速度，平滑調整 Kd", ok: true, result: "接近目標又還很快時自動加大阻尼：超調從 28% 降到 2.4%，空手仍是 0.4 秒。" },
      { text: "把 Kp 調低一半", result: "不抖了，但手臂軟綿綿，重物讓它垂下 3 公分。" },
    ],
  },
  "rob-03-heart-motor-energy": {
    checks: [
      { label: "量蹲起時的電流", key: true, output: "I = 38 A   R = 0.18 Ω\nI²R = 260 W   （散熱極限 110 W）" },
      { label: "查力矩規格", output: "峰值 45 Nm（最多 3 秒）\n連續 16 Nm" },
      { label: "量電池電壓", output: "47.8 V，正常" },
    ],
    causes: [
      { text: "電池供電不足", result: "電壓正常。電壓太低會沒力，不會過熱。" },
      { text: "把峰值力矩當成連續力矩在用", ok: true, result: "對。發熱跟電流平方走，三分鐘的 38 A 遠超過散熱能力。" },
      { text: "馬達品質不良", result: "它撐了三分鐘才斷電，表現和規格一致。" },
    ],
    fixes: [
      { text: "把過熱保護關掉", result: "又撐了 40 秒，然後線圈的絕緣漆燒了。" },
      { text: "加 9:1 減速，讓電流降下來", ok: true, result: "38 A → 14 A，發熱從 260 W 降到 35 W，穩定在 58°C。" },
      { text: "換一顆更大的同款馬達", result: "不熱了，但腿重了 1.2 公斤，髖關節開始過熱。" },
    ],
  },
  "rob-04-joints-gear-load": {
    checks: [
      { label: "算肩關節要出多少力矩", key: true, output: "重物 5 kg × 0.65 m → 32 Nm\n手臂自重 → 22 Nm（占 41%）\n合計 54 Nm" },
      { label: "看重量分布", output: "肘部馬達 1.9 kg，離肩軸 0.33 m\n手臂管 1.1 kg" },
      { label: "查減速機背隙", output: "0.1°，換算到末端約 1 mm" },
    ],
    causes: [
      { text: "減速機背隙太大", result: "背隙只解釋得了 1 mm，下垂是 2 公分。" },
      { text: "手臂自己太重，肩膀先被自己拖累", ok: true, result: "對。四成的力矩花在撐自己，尤其是掛在中間的肘部馬達。" },
      { text: "手臂管太細被壓彎", result: "管子的變形不到 2 mm，主要是關節撐不住。" },
    ],
    fixes: [
      { text: "換成實心鋼棒", result: "手臂變成 6 公斤，還沒抓東西，肩關節就到極限了。" },
      { text: "把肘部馬達移到肩膀旁，用連桿傳動", ok: true, result: "遠端慣量降低 52%，肩部只需要 36 Nm，異音消失。" },
      { text: "肩部馬達加大一倍", result: "抬得起來了，但重量往上傳：現在換腰部過載。" },
    ],
  },
  "rob-05-locomotion-materials-fluid": {
    checks: [
      { label: "量兩種速度的耗電", key: true, output: "10 m/s：120 W\n20 m/s：960 W   （8 倍）" },
      { label: "看外形的阻力係數", output: "Cd = 0.82，前方是平的方盒\nA = 0.04 m²" },
      { label: "看腿管的截面", output: "實心鋁棒 Ø26 mm\n中心部分幾乎不受力" },
    ],
    causes: [
      { text: "高速時馬達效率變差", result: "效率會掉一點，但不會剛好是 8 倍。" },
      { text: "克服阻力的功率跟速度三次方走", ok: true, result: "對。2³ = 8，量到的數字完全吻合。" },
      { text: "電池老化", result: "慢速時的續航和新的一樣。" },
    ],
    fixes: [
      { text: "電池加大一倍", result: "重量多了 3 公斤，升力和阻力都變大，續航只多 20%。" },
      { text: "加流線外殼，腿管改成空心", ok: true, result: "Cd 0.82 → 0.28，阻力功率少 66%。\n空心管輕了 48%，最大彎曲應力反而更低。" },
      { text: "把腿管加粗成更大的實心棒", result: "不會彎了，但每一步都要多抬 1.4 公斤。" },
    ],
  },
};
