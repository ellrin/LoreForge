// Synthetic responses for the browser test only. Never load the user's local packs.
const id = "k8s-campaign";
const stage = {
  id: "control",
  title: "認識中樞與工作機",
  chapterRef: "K8s 調度特區 · 第 01 關",
  summary: "部署一個工作負載時，是誰指派節點，又是誰讓容器開始運作？",
  exitCompetencies: [
    { statement: "分清排程決策和實際執行發生的位置。" },
    { statement: "從 Pod 清單找出工作負載所在的節點。" },
  ],
  manual: {
    overview:
      "調度塔先指派工作位置，再由工作節點啟動容器。對照 NODE 欄位與節點清單，找出它實際部署在哪裡。",
    keyCode: "kubectl get pods -o wide",
  },
  diagram: {
    nodes: [
      { id: "a", label: "排程器", subLabel: "挑選合適的工作節點" },
      { id: "b", label: "工作節點", subLabel: "執行工作負載" },
    ],
    edges: [{ from: "a", to: "b", verb: "指派" }],
  },
  dialogue: [
    {
      speaker: "Echo",
      text: "調度塔剛派出第一個工作，看看 NODE 欄位。它去了哪裡？",
      monitorCode:
        "NAME     READY    STATUS    NODE\nweb-01   1/1      Running   worker-02",
    },
  ],
  quizzes: [
    {
      question: "哪個元件負責為待排程的 Pod 選擇節點？",
      options: ["工作節點上的 kubelet", "控制平面的排程器"],
      answer: 1,
      explanation: "排程器挑選節點，kubelet 負責在節點上執行。",
    },
  ],
  handCardIds: ["list"],
};
export const responses = {
  "/api/health": { ok: true },
  "/api/world": {
    world: {
      schema: "lore.course.world/1",
      hub: { title: "數位學院 · 示範教材" },
      districts: [
        {
          id,
          title: "K8s 調度特區",
          teaserZh: "從控制平面追蹤工作負載，一路走到工作節點。",
          status: "unlocked",
        },
      ],
    },
  },
  ["/api/districts/" + id]: {
    districtId: id,
    buildings: [{ id: "tower", title: stage.title, stageId: stage.id }],
  },
  ["/api/packs/" + id + "/pack.json"]: {
    id,
    stages: ["../invalid", "stages/control.json"],
    cardsFile: "cards.json",
  },
  ["/api/packs/" + id + "/stages/control.json"]: stage,
  ["/api/packs/" + id + "/cards.json"]: {
    cards: [
      {
        id: "list",
        title: "檢視工作負載",
        command: stage.manual.keyCode,
        monitorCode: stage.dialogue[0].monitorCode,
      },
    ],
  },
};
