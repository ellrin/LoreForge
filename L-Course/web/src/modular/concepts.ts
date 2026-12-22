import type { DocSeminarLesson } from "./lectureSeminars";

export type QuestionKind = "what" | "relation" | "apply";
export interface ConceptQuestion { kind: QuestionKind; question: string; answer: string }
export interface ConceptCard {
  term: string;
  summary: string;
  questions: ConceptQuestion[];
  source: string;
  buildingId: string;
}

type QA = [question: string, answer: string];
/** 名稱、一句話、三種問法：它是什麼 / 和誰有關 / 換個情境會怎樣。 */
type Def = [term: string, summary: string, what: QA, relation: QA, apply: QA];

/** What finishing a stage or a lecture teaches. The review asks these back when L-Brain says they are due. */
const TAUGHT: Record<string, Def[]> = {
  "k8s-01-why-k8s-architecture": [
    ["kube-scheduler", "替還沒有落腳處的 Pod 挑一台工作節點。",
      ["kube-scheduler 負責做哪個決定？它自己會啟動容器嗎？", "它只決定新 Pod 要放到哪台節點，並把結果交給 kube-apiserver 記下來；真正啟動容器的是該節點的 kubelet。"],
      ["cordon 一台節點，影響的是 kube-scheduler 還是 kubelet？", "影響 kube-scheduler：這台節點不再被選中。已經在上面跑的 Pod 照常由 kubelet 管理，不會因此被趕走。"],
      ["新 Pod 一直停在 Pending，Events 說 CPU 不足。重啟 kubelet 有用嗎？", "沒有用。Pending 表示排程器找不到放得下它的節點，要調低 requests、釋出資源或加節點。"]],
    ["kubelet", "駐守在每台節點上、把指派給自己的 Pod 跑起來並回報狀態的代理程式。",
      ["一台節點顯示 NotReady，代表誰沒有回報？", "該節點的 kubelet 沒有按時回報心跳；可能是 kubelet 停了、機器掛了，或網路斷了。"],
      ["kubelet 怎麼知道自己該跑哪些 Pod？", "它向 kube-apiserver 監看「已指派給本節點」的 Pod，不會直接讀 etcd，也不聽 kube-scheduler 的指令。"],
      ["控制平面全部停機十分鐘，節點上原本的服務會跟著停嗎？", "不會。kubelet 會讓已經在跑的容器繼續運作；停掉的是新的排程、變更與跨節點的自癒。"]],
  ],
  "k8s-02-yaml-declarative-apply": [
    ["宣告式管理", "只說最後要長什麼樣子，由控制迴圈把現況拉過去。",
      ["宣告式和命令式最大的差別是什麼？", "命令式下的是一個個動作；宣告式記下期望狀態，由系統持續比對並修正，所以重複套用也會得到同樣的結果。"],
      ["為什麼用 kubectl scale 改過的副本數，之後會被同事的 apply 蓋掉？", "因為 YAML 裡寫的才是期望狀態。YAML 沒有跟著改，下一次 apply 就把線上拉回檔案裡的數字。"],
      ["半夜有人手動改了線上設定救火，隔天你要怎麼收尾？", "把同樣的改動寫回 Git 裡的 YAML，先 diff 確認一致，再 apply；否則下次部署就會把救火的改動洗掉。"]],
  ],
  "k8s-03-kubectl-debug-triangle": [
    ["Events 與 logs 的分工", "Events 說平台做了什麼，logs 說程式自己說了什麼。",
      ["什麼時候該先看 describe 的 Events，而不是 logs？", "容器還沒跑起來的時候，例如 Pending 或 ImagePullBackOff：程式沒執行過，自然沒有 logs。"],
      ["ImagePullBackOff 和 CrashLoopBackOff，卡住的位置差在哪裡？", "前者連映像檔都拉不下來，屬於平台層，看 Events；後者容器啟動過又退出，看 logs --previous。"],
      ["Pod 是 Running，但使用者一直收到 500。你從哪裡開始查？", "平台層已經沒事，先看應用程式的 logs；describe 只能幫你確認探針和重啟次數。"]],
  ],
  "k8s-04-pod-anatomy": [
    ["Pod", "K8s 調度的最小單位，裡面的容器共用網路和儲存空間。",
      ["同一個 Pod 裡的兩個容器，為什麼可以用 localhost 互相連線？", "它們共用同一個 Network Namespace，也就是同一個 IP 和同一組埠，因此兩個容器不能用同一個埠號。"],
      ["Pod 和 Sidecar 是什麼關係？", "Sidecar 是和主程式放在同一個 Pod 的輔助容器，跟主程式同生共死，共用網路和 Volume。"],
      ["有人想把網站和資料庫放進同一個 Pod「比較快」。問題在哪裡？", "兩者會被綁著一起擴縮和重啟：網站要三份，資料庫也變三份。生命週期不同的東西應該分成不同的 Pod。"]],
  ],
  "k8s-05-pod-resources-oom": [
    ["requests 與 limits", "requests 決定排得進哪台機器，limits 是執行時的硬上限。",
      ["requests 和 limits 各由誰使用、用在什麼時候？", "requests 給 kube-scheduler 排程時計算空位；limits 由節點核心的 cgroups 在執行時強制。"],
      ["超過 CPU limit 和超過 memory limit，下場有什麼不同？", "CPU 超標只會被限速變慢；記憶體超標會被 OOM Killer 終止，Exit Code 137。"],
      ["把 requests 設得很低、limits 設得很高，會有什麼風險？", "排程器以為每個 Pod 都很省，會塞太多到同一台；大家同時用滿時，節點記憶體不夠就開始驅逐或砍 Pod。"]],
  ],
  "side-docker-isolation": [
    ["Namespace 與 cgroups", "Namespace 管看得到什麼，cgroups 管用得到多少。",
      ["容器和虛擬機最根本的差別是什麼？", "容器共用主機的核心，只靠 Namespace 隔離視野、cgroups 限制用量；虛擬機則有自己的一套核心。"],
      ["K8s 的 memory limit 最後是由哪個核心機制執行？", "cgroups。kubelet 透過容器執行環境把 limit 寫進該容器的 cgroup，超過就由核心處理。"],
      ["容器裡的 ps 只看得到自己，代表它不會拖慢隔壁的容器嗎？", "不代表。看不到是 Namespace 的效果；沒有設 cgroups 上限的話，它照樣可以把 CPU 搶光。"]],
  ],
  "k8s-07-replicaset-healing-scale": [
    ["ReplicaSet 與 Label Selector", "用標籤數出現在有幾個副本，多退少補。",
      ["ReplicaSet 怎麼認出哪些 Pod 是自己的？", "靠 Label Selector 比對標籤，不看 Pod 的名字。"],
      ["ReplicaSet 和 Service 都用 Label Selector，目的有什麼不同？", "ReplicaSet 用它計算副本數；Service 用它決定流量要送給誰。"],
      ["把一個正在跑的 Pod 的標籤改掉，會發生什麼事？", "它脫離 ReplicaSet 的計數，ReplicaSet 會補一個新的；原本那個繼續跑但沒人管。這招常用來把問題 Pod 留下來查。"]],
  ],
  "k8s-08-deployment-rolling-update": [
    ["滾動升級", "新副本就緒一個，才下架一個舊副本。",
      ["新版一直沒有通過 Readiness Probe，服務為什麼沒有中斷？", "沒就緒的 Pod 不會被加入流量，舊副本也不會繼續被下架，升級停在原地等。"],
      ["Deployment 和 ReplicaSet 是什麼關係？", "每個版本對應一個 ReplicaSet；Deployment 負責在它們之間搬副本，所以回滾只是把副本搬回舊的那個。"],
      ["Readiness Probe 只檢查「程序有在跑」，新版卻連不上資料庫。滾動升級保護得了你嗎？", "保護不了。探針會通過，壞掉的新版照樣接流量。探針要檢查「真的能服務」才有用。"]],
  ],
  "k8s-10-service-clusterip-endpoints": [
    ["Service 與 Endpoints", "Service 給固定入口，Endpoints 是背後此刻健康的 Pod 清單。",
      ["Service 的 Endpoints 是空的，最先檢查哪兩件事？", "Service 的 selector 和 Pod 的 labels 是否完全一致，以及 Pod 是否通過 Readiness Probe。"],
      ["Pod 重建後 IP 變了，為什麼呼叫端不用改？", "呼叫端連的是 Service 的 ClusterIP 或名稱；Endpoints 會自動換成新 Pod 的 IP。"],
      ["Pod 全部 Running，Endpoints 卻只有一半。可能是什麼原因？", "另一半沒有通過 Readiness Probe。Running 只代表容器在跑，不代表準備好接流量。"]],
  ],
  "k8s-12-coredns-microservices": [
    ["CoreDNS 服務名稱", "把服務名稱翻譯成 ClusterIP；短名稱只在同一個 Namespace 有效。",
      ["從別的 Namespace 呼叫 data 裡的 db-svc，名稱要怎麼寫？", "db-svc.data，或完整的 db-svc.data.svc.cluster.local。"],
      ["DNS 名稱、ClusterIP、Endpoints 三者怎麼接在一起？", "名稱由 CoreDNS 解析成 ClusterIP，連到 ClusterIP 的流量再依 Endpoints 分給健康的 Pod。"],
      ["名稱解析成功，但連線逾時。問題還在 DNS 嗎？", "不在。DNS 已經完成它的工作，往下查 Endpoints 是否為空、埠號是否正確、有沒有網路政策擋住。"]],
  ],
  "ray-01-operator-cluster": [
    ["Operator Pattern", "CRD 教 K8s 認識新物件，控制器負責讓它成真。",
      ["只裝了 RayCluster 的 CRD、沒裝 Operator，提交 YAML 會怎樣？", "會被接受並存進 etcd，但不會有任何 Pod 出現，因為沒有人在調和它。"],
      ["Operator 和內建的 Deployment 控制器有什麼相同的地方？", "都是同一種控制迴圈：監看物件、比較期望與現況、動手補上差距；差別只在它懂的是哪個領域。"],
      ["你手動刪掉一個 Ray GPU Worker Pod，接著會發生什麼事？", "KubeRay Operator 發現數量比 RayCluster 寫的少，自動補一個。真的要減少，得改 RayCluster 的規格。"]],
  ],
  "rob-01-brain-rl-jax": [
    ["Domain Randomization", "訓練時故意讓模擬世界每次都不一樣，逼策略學會適應。",
      ["為什麼模擬器裡走得很順，上真機卻打滑？", "模擬的摩擦、延遲、重量都是固定的理想值；策略只學會了那一個世界，真實地板落在它沒見過的範圍。"],
      ["它和「建一個更準的模擬器」，解決的是同一個問題嗎？", "是同一個落差（sim-to-real gap），做法相反：一個把模型弄準，一個讓策略對不準也不在意。兩者常一起用。"],
      ["把摩擦係數的範圍隨機到極端大，一定更好嗎？", "不一定。範圍太寬會讓策略過度保守，走得慢又費力；範圍應該涵蓋真實可能的變化，並用真機資料修正。"]],
  ],
  "rob-02-brain-fuzzy-pid": [
    ["模糊控制", "用「有點大、差不多」這種平滑的程度來調整增益，取代硬門檻。",
      ["隸屬函數為什麼要互相重疊？", "讓一個輸入同時屬於相鄰兩類、各占一部分，輸出才會連續變化，不會在門檻上突然跳動。"],
      ["模糊規則和 PID 是二選一嗎？", "不是。常見做法是讓模糊規則依誤差和誤差變化率即時調整 PID 的 Kp、Kd。"],
      ["手臂快到目標、速度卻還很快，規則該把 Kd 調高還是調低？", "調高，加大煞車。誤差大、速度慢的時候才把阻尼放低讓它加速。"]],
  ],
  "rob-03-heart-motor-energy": [
    ["銅損 I²R", "馬達線圈的發熱和電流平方成正比。",
      ["電流變成 2 倍，線圈發熱變成幾倍？", "4 倍，因為 P = I²R。"],
      ["減速比和銅損有什麼關係？", "同樣的關節力矩，減速比越大，馬達需要的力矩越小，電流跟著變小，發熱以平方下降；代價是反射慣量變大、速度變低。"],
      ["規格寫峰值 45 Nm，讓它一直出 40 Nm 可以嗎？", "通常不行。峰值只撐得了幾秒，長時間輸出要看連續力矩，那是由散熱決定的。"]],
  ],
  "rob-04-joints-gear-load": [
    ["遠端慣量", "放在肢體末端的重量，轉動起來特別吃力。",
      ["為什麼要把肘部馬達搬到肩膀附近？", "轉動慣量和距離平方成正比，重量離轉軸越近，肩關節加速和支撐所需的力矩越小。"],
      ["行星減速和諧波減速各換到了什麼？", "諧波幾乎沒有背隙、精度高，但怕衝擊；行星耐衝擊、容易反向驅動，但有背隙。腿常用行星，精密手臂常用諧波。"],
      ["把手臂改成實心鋼棒來減少下垂，會怎樣？", "剛度提高，但自重增加更多，肩關節要先花力矩撐住手臂自己，能抬的重量反而變少。"]],
  ],
  "rob-05-locomotion-materials-fluid": [
    ["截面慣性矩", "材料離中心越遠，越能抵抗彎曲。",
      ["同樣重量，空心管為什麼比實心棒耐彎？", "彎曲時中心幾乎不受力，把材料移到外圍能大幅提高截面慣性矩 I，應力 σ = My/I 就下降。"],
      ["截面慣性矩和轉動慣量是同一件事嗎？", "不是。前者描述截面抗彎，單位是長度的四次方；後者描述質量抵抗轉動，單位是質量乘長度平方。"],
      ["管壁一直做薄、外徑一直加大，會一直變好嗎？", "不會。壁太薄會先局部挫曲（凹陷），那時抗彎公式就不適用了。"]],
    ["阻力功率 v³", "速度變兩倍，克服流體阻力的功率要八倍。",
      ["為什麼功率是速度的三次方，而不是平方？", "阻力和 v² 成正比，功率等於力乘速度，所以再多一個 v。"],
      ["降低阻力係數 Cd 和加大電池，哪個比較治本？", "降低 Cd 直接減少每一秒的耗能；加大電池增加重量，速度越高越得不償失。"],
      ["同一段路用兩倍速度飛完，只看阻力，總能量變成幾倍？", "4 倍。功率 8 倍，但時間只有一半。"]],
  ],
  // ── 講堂 ──
  "doc-k8s-01": [
    ["kube-apiserver", "控制平面唯一的入口，所有讀寫都經過它。",
      ["為什麼不能繞過 kube-apiserver 直接改 etcd？", "身分驗證、授權和格式檢查都在這裡；繞過它，壞資料會直接成為整個叢集的真相，也沒有紀錄可查。"],
      ["kube-apiserver 和 etcd 怎麼分工？", "kube-apiserver 把關並提供 API，本身不保存狀態；etcd 只負責可靠地保存，而且只有 kube-apiserver 會直接讀寫它。"],
      ["kube-apiserver 暫時連不上，使用者正在用的網站會馬上斷線嗎？", "不會。已經在跑的容器和流量轉發照舊，斷的是變更、排程和自癒。"]],
    ["etcd", "保存整個叢集期望狀態與現況的資料庫。",
      ["etcd 裡存的是什麼？", "所有 K8s 物件的狀態，例如 Deployment 要幾個副本、Pod 被指派到哪台節點。"],
      ["為什麼 etcd 通常放三台或五台，而不是兩台？", "它要過半數同意才能寫入。兩台壞一台就停擺；三台可以壞一台，五台可以壞兩台。"],
      ["整個叢集要搬家或重建，最重要的備份是哪一份？", "etcd 的快照（或 Git 裡完整的 YAML）加上應用程式自己的資料；節點本身可以隨時重裝。"]],
  ],
  "doc-kr-01": [
    ["CRD", "替 Kubernetes API 註冊一種新的物件和它的欄位。",
      ["CRD 自己會建立 Pod 嗎？", "不會。它只讓 kube-apiserver 認得、檢查並保存新物件；動手的是對應的控制器。"],
      ["CRD 和 Operator 是什麼關係？", "CRD 定義「能說什麼」，Operator 的控制器負責「說了之後做到」。兩者合起來才是 Operator Pattern。"],
      ["YAML 裡把欄位名打錯，會在哪一關被擋下來？", "提交給 kube-apiserver 的時候，依 CRD 的 schema 檢查；控制器還沒看到它。"]],
  ],
  "doc-paper-robotics-control-survey": [
    ["ZMP", "讓地面反力的作用點留在腳掌範圍內，機器人就不會翻。",
      ["ZMP 步行為什麼總是彎著膝蓋慢慢走？", "它假設腳掌平貼地面、重心高度固定，才能把動力學化簡成線性倒單擺，因此不能騰空，也不敢大動作。"],
      ["從 ZMP 到 MPC，最大的改變是什麼？", "從「事先規劃好、每一刻都要穩」變成「每一刻重新預測未來一小段，允許暫時不穩」，因此能跑跳、被推也能救回來。"],
      ["機器人單腳跳起、雙腳都離地時，還能用 ZMP 判斷穩定嗎？", "不能。沒有接觸就沒有支撐範圍，ZMP 沒有定義。"]],
    ["MPC 與 RL 的取捨", "MPC 靠模型即時求解，RL 把計算搬到訓練時。",
      ["MPC 每一次控制迴圈在做什麼？", "用動力學模型預測未來一小段時間，解出滿足摩擦等限制的最佳接觸力，只執行第一步，然後重來。"],
      ["RL 策略接手步態之後，為什麼底層還留著 1 kHz 的 PD？", "策略大約每 20 毫秒才更新一次目標；中間的衝擊和誤差要靠高頻 PD 即時吸收。"],
      ["任務需要保證「絕不超過某個接觸力」，你會先考慮哪一種？", "MPC，因為限制可以直接寫進最佳化問題；RL 只能用獎勵鼓勵，沒有保證，除非外加安全層。"]],
  ],
  "math-robotics-pid": [
    ["微分阻尼 K_d", "出力和速度方向相反，在到達目標前先煞車。",
      ["只加大 K_p 為什麼會來回震盪？", "K_p 像彈簧，到達目標時關節還帶著速度，沒有東西把動能吃掉，就會衝過頭再被拉回來。"],
      ["K_p、K_i、K_d 各自看誤差的哪一面？", "K_p 看現在的誤差，K_i 看累積下來的誤差，K_d 看誤差變化得多快。"],
      ["感測器雜訊很大時，把 K_d 調得很高會怎樣？", "微分會放大高頻雜訊，馬達抖動發燙。要先濾波，或改用速度估測。"]],
  ],
  "math-robotics-fuzzy": [
    ["解模糊化", "把多條模糊規則的結論合成一個實際的輸出。",
      ["重心法怎麼得到最後的輸出？", "把各規則輸出的集合依成立程度截切後合併，取整塊面積的重心。"],
      ["為什麼輸出會是平滑的？", "輸入改變時各規則的成立程度是漸變的，重心也跟著慢慢移動，不會跳。"],
      ["規則越多越好嗎？", "不是。輸入一多，規則數會相乘暴增，也很難檢查互相矛盾；通常只留兩三個輸入。"]],
  ],
  "math-robotics-dynamics": [
    ["重力前饋 g(q)", "先算出撐住自己需要的力矩，直接加上去。",
      ["有了 PID，為什麼還要重力前饋？", "PID 要先有誤差才會出力；前饋不必等手臂下垂就先抵銷重力，回授只需處理剩下的小誤差。"],
      ["前饋和積分項都能消除靜態下垂，差在哪裡？", "積分要時間累積，換姿勢又要重來；前饋依當下姿勢立刻算出，但要有準確的模型。"],
      ["手上多了一個模型不知道的 2 公斤重物，前饋還夠嗎？", "不夠，差額會變成穩態誤差，要靠小幅積分補上，或重新估計負載。"]],
  ],
  "math-k8s-hpa": [
    ["HPA 擴容公式", "副本數 = ⌈目前副本數 × 目前用量 ÷ 目標用量⌉。",
      ["4 個副本、CPU 用量 90%、目標 60%，HPA 會擴到幾個？", "⌈4 × 90 ÷ 60⌉ = 6 個。"],
      ["為什麼無條件進位，不四捨五入？", "少算一個副本會讓每個都超過目標用量；寧可多一點餘裕。"],
      ["沒有設定 requests 的 Deployment，可以用 CPU 百分比做 HPA 嗎？", "不行。百分比是相對於 requests 算出來的，沒有分母就算不出來。"]],
  ],
  "math-llm-attention": [
    ["縮放點積注意力", "用 Q 和 K 的相似度決定要從哪些 V 拿多少資訊。",
      ["為什麼要除以 √d_k？", "維度越高，點積的數值散得越開，softmax 會變得只選一個，梯度幾乎消失；除以 √d_k 把尺度拉回來。"],
      ["它取代了 RNN 的哪個弱點？", "RNN 要一步一步傳，遠處的資訊會淡掉，也不能平行；注意力讓每個位置直接看到所有位置。"],
      ["序列長度變成兩倍，注意力矩陣的大小變成幾倍？", "4 倍，因為每個位置都要和每個位置比對。這就是長上下文昂貴的原因。"]],
  ],
  "math-focal-loss": [
    ["Focal Loss", "把已經有把握的樣本權重壓低，讓訓練專心在難的樣本。",
      ["(1 − p_t)^γ 這一項做了什麼？", "模型越有把握（p_t 接近 1），這一項越接近 0，那個樣本的損失就幾乎不算。"],
      ["它和「給少數類別加權重」解決的是同一件事嗎？", "不完全是。類別權重處理數量不平衡；Focal Loss 處理難易不平衡，兩者常一起用。"],
      ["標註有很多錯誤時，把 γ 調大可能有什麼副作用？", "標錯的樣本永遠「很難」，會得到最大的注意力，模型反而去學錯的標籤。"]],
  ],
  "math-materials-beam": [
    ["彎曲應力 σ = My/I", "離中心軸越遠，受的拉壓越大。",
      ["梁彎曲時，哪裡的應力最大、哪裡是零？", "最外側最大，中性軸上是零。"],
      ["外徑加倍的實心圓棒，抗彎的 I 變成幾倍？", "16 倍，因為 I 和直徑四次方成正比；重量只變 4 倍。"],
      ["腿管最常在哪裡斷？你會怎麼加強？", "通常在彎矩最大又有開孔或轉角的地方，因為應力集中；加大圓角、把孔移到中性軸附近，比整根加厚有效。"]],
  ],
  "math-fluid-drag": [
    ["流體阻力", "阻力和速度平方、迎風面積、阻力係數成正比。",
      ["½ρv²C_dA 裡，設計者最能改變的是哪兩項？", "外形決定的 C_d 和迎風面積 A；空氣密度改不了，速度是任務要求。"],
      ["阻力和功率差在哪裡？", "阻力是力，和 v² 成正比；克服它要的功率再乘一次速度，和 v³ 成正比。"],
      ["在水裡和空氣中用同樣速度前進，阻力差多少量級？", "約 800 倍，因為水的密度大約是空氣的 800 倍。所以水下載具都很慢、很流線。"]],
  ],
};

/** 講堂的同一堂課有幾個代號。 */
export function lectureKey(id: string): string {
  if (id === "math-transformer-attention") return "math-llm-attention";
  if (/^(doc|flow)-k8s-(01|control)/.test(id)) return "doc-k8s-01";
  if (/^doc-kr-01/.test(id)) return "doc-kr-01";
  return id;
}

export function conceptsOf(id: string, buildingId: string, kind: "lecture" | "stage"): ConceptCard[] {
  const source = kind === "lecture" ? `lore-crs://lecture/${encodeURIComponent(id)}` : "";
  return (TAUGHT[kind === "lecture" ? lectureKey(id) : id] ?? []).map(([term, summary, what, relation, apply]) => ({
    term, summary, source, buildingId,
    questions: ([["what", what], ["relation", relation], ["apply", apply]] as const)
      .map(([k, [question, answer]]) => ({ kind: k, question, answer })),
  }));
}

/** A document lecture without its own cards: its quiz is what comes back for review. */
export function conceptsOfLesson(lesson: DocSeminarLesson, buildingId: string): ConceptCard[] {
  const own = conceptsOf(lesson.id, buildingId, "lecture");
  if (own.length > 0) return own;
  const kinds: QuestionKind[] = ["what", "relation", "apply"];
  const questions = lesson.quizzes.slice(0, 3).map((q, i) => ({
    kind: kinds[i], question: q.question, answer: `${q.options[q.answer] ?? ""}。${q.explanation}`,
  }));
  if (questions.length === 0) return [];
  return [{ term: lesson.title, summary: lesson.summary, questions, buildingId, source: `lore-crs://lecture/${encodeURIComponent(lesson.id)}` }];
}
