//! What L-Course offers through L-Echo while it is in front (`lore_shell::focus`, `docs/echo-focus.md`):
//! `ask` (`Kind::Talk`, `typed`): 問這堂課. L-Echo is the teaching assistant in class: the page reports the
//! lesson and the passage on the board as its state, so a question needs no explaining of where he is.
//! Nothing is kept here: the page reports, the brief is built from that report.

use std::sync::Arc;

use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, TurnDone};
use serde_json::{Value, json};

/// Longest piece of the board given to the model (characters).
const CUT: usize = 1500;

pub struct CourseHost;

pub fn host() -> Arc<dyn Host> {
    Arc::new(CourseHost)
}

fn field<'a>(state: &'a Value, key: &str) -> &'a str {
    state[key].as_str().unwrap_or("").trim()
}

impl Host for CourseHost {
    fn functions(&self, doc: &str, _state: &Value) -> Vec<Function> {
        if doc.trim().is_empty() {
            return vec![];
        }
        let f = |id: &str, label: &str, icon: &str, typed| Function { id: id.into(), label: label.into(), icon: icon.into(), kind: Kind::Talk, needs: Needs::Doc, typed };
        vec![f("ask", "問這堂課", "chat", true), f("simpler", "講簡單一點", "spark", false), f("quiz", "考我這一段", "check", false)]
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        Box::pin(async move {
            let s = &req.state;
            let (course, section, said, board) = (field(s, "course"), field(s, "section"), field(s, "said"), field(s, "board"));
            if course.is_empty() {
                return Err((409, "先進教室開始上課".into()));
            }
            let message = match (req.question.trim(), req.function.as_str()) {
                (q, _) if !q.is_empty() => q.to_string(),
                (_, "simpler") => "這一段我沒聽懂，換個更簡單的說法，舉一個生活裡的例子。".into(),
                (_, "quiz") => "針對這一段問我一題，先不要給答案。".into(),
                (_, "ask") => "這一段的重點是什麼？".into(),
                (_, f) => return Err((404, format!("L-Course 沒有這個功能：{f}"))),
            };
            let cut = |t: &str| t.chars().take(CUT).collect::<String>();
            let mut context = format!("〔正在上的課〕{course}\n〔這一段〕{section}\n");
            for (name, text) in [("老師剛說", said), ("黑板上", board)] {
                if !text.is_empty() {
                    context += &format!("〔{name}〕{}\n", cut(text));
                }
            }
            Ok(Brief {
                rules: "你是這堂課的助教，坐在學生旁邊小聲幫忙。用台灣繁體中文，術語保留英文，2 到 4 句。緊扣附上的這一段；附上的內容沒有、你又不確定的事，直接說不確定。".into(),
                context,
                message,
                persona: true,
                record: json!({ "kind": req.function }),
                ..Default::default()
            })
        })
    }

    fn turn(&self, _done: TurnDone) -> Fut<()> {
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(function: &str, question: &str, state: Value) -> BriefRequest {
        BriefRequest { function: function.into(), doc: "lesson-1".into(), state, selection: None, question: question.into() }
    }

    #[tokio::test]
    async fn the_assistant_gets_the_passage_on_the_board_and_only_in_class() {
        let h = CourseHost;
        assert!(h.functions("", &Value::Null).is_empty(), "outside a lesson there is nothing to ask about");
        assert_eq!(h.functions("lesson-1", &Value::Null).iter().filter(|f| f.typed).count(), 1);
        let s = json!({ "course": "機器人強化學習", "section": "獎勵函數", "said": "跌倒要扣分", "board": "r = v - e" });
        let b = h.brief(ask("ask", "為什麼要扣分？", s.clone())).await.unwrap();
        assert_eq!(b.message, "為什麼要扣分？");
        for part in ["機器人強化學習", "獎勵函數", "跌倒要扣分", "r = v - e"] {
            assert!(b.context.contains(part), "{part}");
        }
        assert!(h.brief(ask("quiz", "", s)).await.unwrap().message.contains("不要給答案"));
        assert_eq!(h.brief(ask("ask", "嗨", Value::Null)).await.unwrap_err().0, 409);
    }
}
