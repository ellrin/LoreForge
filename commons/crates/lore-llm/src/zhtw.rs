//! Taiwan usage for model replies (from L-Paper).
//!
//! Models asked for Traditional Chinese slip: a Simplified character in a
//! Traditional sentence (不够, 之后), a whole Simplified clause, or Traditional
//! characters with the mainland's words (數據, 網絡, 視頻, 信息, 代碼).
//! [`to_taiwan`] puts all of it right and leaves English, LaTeX and JSON
//! structure alone:
//!
//! 1. Simplified → Traditional. Only a character that can be Simplified is
//!    changed (够, or 后 which is also a Traditional character), and it is read
//!    in its context: the run of Chinese around it is first written in
//!    Simplified, so OpenCC's phrase table, which is keyed in Simplified, sees
//!    头发 and answers 頭髮. A character that is only Traditional is never
//!    replaced. (Running the Simplified table over Traditional text as it stands
//!    damages it: 風向明顯 → 風嚮明顯, because the table knows 向明 → 嚮明.)
//! 2. Taiwan's words for the mainland's (資料, 網路, 影片, 資訊, 程式碼), from
//!    OpenCC's Taiwan phrase table, the longest word at each place; [`OURS`]
//!    are the entries that differ from it.
//! 3. Taiwan's forms of a character (裏 → 裡, 爲 → 為).
//!
//! A reply that comes in pieces goes through [`Clauses`], never piece by
//! piece: a word cut in two (数 then 据) is in no table.
//!
//! Known cost: a family name that is also a Simplified form (余, 范, 朴) is
//! read as the Simplified one unless a phrase says otherwise.

use ferrous_opencc::{OpenCC, config::BuiltinConfig};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// Entries that differ from OpenCC's Taiwan phrase table (a word → what is written for it).
///
/// The table was made for software text. A word that is itself standard in Taiwan, where the
/// table's answer changes the meaning, stays as written: 參數 "parameter" (→ 引數 "argument"),
/// 函數 (→ 函式), 研究對象 (→ 物件), 血液循環 (→ 迴圈), 交互作用 (→ 互動), 文件 "document"
/// (→ 檔案 "file"), 支持 "to back a claim" (→ 支援). Longer words still follow the table
/// (文件夾 → 資料夾, 交互式 → 互動式, 構造函數 → 建構函式).
const OURS: &[(&str, &str)] = &[
    // standard in Taiwan with a meaning of its own: as written
    ("文件", "文件"),
    ("支持", "支持"),
    ("參數", "參數"),
    ("函數", "函數"),
    ("對象", "對象"),
    ("循環", "循環"),
    ("交互", "交互"),
    ("類型", "類型"),
    ("項目", "項目"),
    ("程序", "程序"),
    ("局部", "局部"),
    ("聯繫", "聯繫"),
    ("保存", "保存"),
    ("通過", "通過"),
    ("聲明", "聲明"),
    ("設備", "設備"),
    ("設置", "設置"),
    ("連接", "連接"),
    ("運行", "運行"),
    ("高級", "高級"),
    ("低級", "低級"),
    ("實例", "實例"),
    ("消息", "消息"),
    ("像素", "像素"),
    ("映射", "映射"),
    ("鏡像", "鏡像"),
    ("範式", "範式"),
    ("分區", "分區"),
    ("登錄", "登錄"),
    ("審覈", "審核"),
    ("呼出", "呼出"),
    ("剪切", "剪切"),
    ("溢出", "溢出"),
    ("禁用", "禁用"),
    ("界面", "界面"),
    ("社區", "社區"),
    ("視圖", "視圖"),
    ("算子", "算子"),
    ("擴展", "擴展"),
    ("權限", "權限"),
    ("持久性", "持久性"),
    ("發佈", "發佈"),
    ("綁定", "綁定"),
    ("腳本", "腳本"),
    // the mainland's word, with Taiwan's word where the table's is not one
    ("全局", "全域"),
    ("激活", "活化"),
    ("捲積", "卷積"),
    // short entries of the table that are found across two other words (目的士兵, 包羅萬象, 乍得知)
    ("的士", "的士"),
    ("萬象", "萬象"),
    ("乍得", "乍得"),
];

/// A character the phrase table would rewrite that is Taiwan's own writing as it stands
/// (平台, 了解, 家具, 折合, 朱紅): (written, the table's answer).
const AS_WRITTEN: &[(char, char)] = &[('台', '臺'), ('了', '瞭'), ('家', '傢'), ('折', '摺'), ('朱', '硃')];

/// OpenCC's Simplified → Traditional characters: `key<TAB>candidates…`.
const ST_CHARACTERS: &str = include_str!("../opencc/STCharacters.txt");
/// OpenCC's mainland → Taiwan words: `key<TAB>candidates…` (the first is used).
const TW_PHRASES: &str = include_str!("../opencc/TWPhrases.txt");

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}')
}

struct Tables {
    simplify: OpenCC,
    s2t: OpenCC,
    variants: OpenCC,
    /// Every character that stands for another in Simplified text: only Simplified (够, 们, 这)
    /// or also a Traditional character of its own (后, 里, 干).
    may_be_simplified: HashSet<char>,
    only_simplified: HashSet<char>,
    /// A word → what is written for it; the first characters of the words; the longest word.
    words: HashMap<Vec<char>, String>,
    firsts: HashSet<char>,
    longest: usize,
}

fn rows(table: &'static str) -> impl Iterator<Item = (&'static str, Vec<&'static str>)> {
    table.lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
        let (key, values) = l.split_once('\t')?;
        Some((key, values.split_whitespace().collect()))
    })
}

fn tables() -> Option<&'static Tables> {
    static T: OnceLock<Option<Tables>> = OnceLock::new();
    T.get_or_init(|| {
        let one = |s: &str| {
            let mut it = s.chars();
            it.next().filter(|_| it.next().is_none())
        };
        let (mut may_be_simplified, mut only_simplified) = (HashSet::new(), HashSet::new());
        for (key, forms) in rows(ST_CHARACTERS) {
            let Some(k) = one(key) else { continue };
            may_be_simplified.insert(k);
            if !forms.iter().any(|f| *f == key) {
                only_simplified.insert(k);
            }
        }
        let variants = OpenCC::from_config(BuiltinConfig::T2tw).ok()?;
        // a word is found in OpenCC's writing (集羣, 審覈) and in Taiwan's (集群, 審核)
        let mut words = HashMap::new();
        let table = rows(TW_PHRASES).filter_map(|(k, forms)| Some((k, *forms.first()?)));
        for (key, word) in table.chain(OURS.iter().copied()) {
            for k in [key.to_string(), variants.convert(key)] {
                words.insert(k.chars().collect::<Vec<char>>(), word.to_string());
            }
        }
        let firsts = words.keys().filter_map(|k| k.first().copied()).collect();
        let longest = words.keys().map(Vec::len).max().unwrap_or(0);
        Some(Tables {
            simplify: OpenCC::from_config(BuiltinConfig::T2s).ok()?,
            s2t: OpenCC::from_config(BuiltinConfig::S2t).ok()?,
            variants,
            may_be_simplified,
            only_simplified,
            words,
            firsts,
            longest,
        })
    })
    .as_ref()
}

/// One run of Chinese characters with what is Simplified in it made Traditional.
fn traditional_run(t: &Tables, run: &[char]) -> String {
    let same: String = run.iter().collect();
    if !run.iter().any(|c| t.may_be_simplified.contains(c)) {
        return same;
    }
    // the whole run in Simplified is the context the phrase table reads
    let turned: Vec<char> = t.s2t.convert(&t.simplify.convert(&same)).chars().collect();
    if turned.len() != run.len() {
        // no place by place answer: the table as it is, and only when something must change
        return if run.iter().any(|c| t.only_simplified.contains(c)) { t.s2t.convert(&same) } else { same };
    }
    run.iter().zip(turned).map(|(c, x)| if t.may_be_simplified.contains(c) && !AS_WRITTEN.contains(&(*c, x)) { x } else { *c }).collect()
}

/// Taiwan's words in place of the mainland's: at each place the longest word of the table.
fn taiwan_words(t: &Tables, text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let hit = if t.firsts.contains(&chars[i]) { (1..=t.longest.min(chars.len() - i)).rev().find_map(|n| t.words.get(&chars[i..i + n]).map(|w| (n, w))) } else { None };
        match hit {
            Some((n, w)) => {
                out.push_str(w);
                i += n;
            }
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

/// Rewrite Chinese text in Traditional characters and Taiwan usage; text without Chinese comes
/// back unchanged, and so does everything in it that is not Chinese.
pub fn to_taiwan(text: &str) -> String {
    if !text.chars().any(is_cjk) {
        return text.to_string();
    }
    let Some(t) = tables() else {
        return text.to_string();
    };
    let chars: Vec<char> = text.chars().collect();
    let mut s = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if !is_cjk(chars[i]) {
            s.push(chars[i]);
            i += 1;
            continue;
        }
        let end = (i..chars.len()).find(|j| !is_cjk(chars[*j])).unwrap_or(chars.len());
        s.push_str(&traditional_run(t, &chars[i..end]));
        i = end;
    }
    t.variants.convert(&taiwan_words(t, &s))
}

/// A reply on its way to the reader, converted clause by clause. A word may come in two pieces
/// (数 then 据), and only the whole word is in a table, so a piece is held until a punctuation
/// mark or a space ends the clause it is in; no word goes across one.
#[derive(Default)]
pub struct Clauses {
    held: String,
    said: String,
}

impl Clauses {
    /// A clause without any mark is let go at this many characters.
    const HOLD_MAX: usize = 48;

    fn breaks(c: char) -> bool {
        c.is_whitespace() || c.is_ascii_punctuation() || matches!(c, '，' | '。' | '、' | '；' | '：' | '！' | '？' | '「' | '」' | '『' | '』' | '（' | '）' | '《' | '》' | '…' | '—')
    }

    /// What may be shown now that `piece` came (empty while a clause is still open).
    pub fn push(&mut self, piece: &str) -> String {
        self.held.push_str(piece);
        let cut = match self.held.char_indices().rev().find(|(_, c)| Self::breaks(*c)) {
            Some((i, c)) => i + c.len_utf8(),
            None if self.held.chars().count() > Self::HOLD_MAX => self.held.len(),
            None => return String::new(),
        };
        let out = to_taiwan(&self.held[..cut]);
        self.held.drain(..cut);
        self.said.push_str(&out);
        out
    }

    /// The end of the reply: what was still held, and everything that was shown.
    pub fn finish(&mut self) -> (String, String) {
        let rest = to_taiwan(&std::mem::take(&mut self.held));
        self.said.push_str(&rest);
        (rest, self.said.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::to_taiwan;
    use super::Clauses;

    #[test]
    fn mainland_terms_become_taiwan_usage() {
        assert_eq!(to_taiwan("生成對抗網絡降低對標註數據的依賴。"), "生成對抗網路降低對標註資料的依賴。");
        assert_eq!(to_taiwan("我们用开源软件处理视频信息，代码放在服务器上。"), "我們用開源軟體處理影片資訊，程式碼放在伺服器上。");
    }

    #[test]
    fn taiwan_text_is_left_alone() {
        for s in ["她的頭髮乾淨，後面的著作在里程碑之後發表。", "物體的質量與加速度成正比。", "請參考附件文件與專案計畫書。"] {
            assert_eq!(to_taiwan(s), s);
        }
    }

    /// A Traditional sentence with a Simplified slip in it: the slip is put right, in its
    /// context, and nothing that was right is touched.
    #[test]
    fn a_simplified_character_in_traditional_text_is_put_right() {
        assert_eq!(to_taiwan("統計上可能不够，需要更多樣本。"), "統計上可能不夠，需要更多樣本。");
        assert_eq!(to_taiwan("這個結果发表之后，頭发的問題還在。"), "這個結果發表之後，頭髮的問題還在。");
        assert_eq!(to_taiwan("之后我们再看。"), "之後我們再看。");
        // a slip that is also a Traditional character of its own, with nothing Simplified beside it
        assert_eq!(to_taiwan("做完之后，我們再決定。"), "做完之後，我們再決定。");
        assert_eq!(to_taiwan("這里的資料不够。"), "這裡的資料不夠。");
        assert_eq!(to_taiwan("那么這個方法只适用于窄街嗎？"), "那麼這個方法只適用於窄街嗎？");
        assert_eq!(to_taiwan("由于樣本少，并且制造的過程不同，根据特征再分。"), "由於樣本少，並且製造的過程不同，根據特徵再分。");
        assert_eq!(to_taiwan("台风過后，台灯還亮著。"), "颱風過後，檯燈還亮著。");
    }

    /// The Simplified table damages Traditional text (it knows 向明 → 嚮明); what is written
    /// in Taiwan's way comes back as it was.
    #[test]
    fn traditional_text_comes_back_as_it_was() {
        for s in [
            "午後的風向明顯拉低同一條街兩側的溫差。",
            "皇后在里程碑旁的麵店裡，只有一隻貓。",
            "他乾脆把系統的說明寫在後面，並支持這個論點。",
            "面向讀者的說明",
            "波谷與波峰之間的距離，在峽谷與山谷的量測結果不同。",
            "這個平台在台灣的電台播出，颱風過後才恢復。",
            "若干樣本受到干擾，相干性下降，乾燥的樹幹較多。",
            "松樹的樹冠較鬆散，漏斗狀的雲在北斗七星下方。",
            "表一列出各系所的資料，手錶記錄的時間只差一秒，關係不大。",
            "葉片的鹹度與游離的離子有關，旅遊資料另計。",
            "折合三成，朱紅色的硃砂，家具與傢俱，了解與瞭望。",
            "開闢新的方向，復辟，僕人與前仆後繼。",
            "憂鬱與馥郁，防禦與御用，山嶽與岳父，紮實與掙扎，征服與徵求。",
        ] {
            assert_eq!(to_taiwan(s), s);
        }
        // also when Simplified clauses stand next to it
        assert_eq!(to_taiwan("我们发现：午後的風向明顯改變。"), "我們發現：午後的風向明顯改變。");
    }

    /// The word table was made for software text: a word that is standard in Taiwan with a
    /// meaning of its own stays, a longer word of the table is still replaced.
    #[test]
    fn words_that_are_taiwan_s_own_stay_and_longer_ones_follow_the_table() {
        let own = "模型的參數與損失函數，研究對象的血液循環，交互作用的類型，檢查項目與手術程序，局部的像素。";
        assert_eq!(to_taiwan(own), own);
        assert_eq!(to_taiwan("文件夾裡的文件"), "資料夾裡的文件");
        assert_eq!(to_taiwan("交互式的界面與構造函數"), "互動式的界面與建構函式");
        assert_eq!(to_taiwan("全局的卷积与激活函数"), "全域的卷積與活化函數");
        // the table writes 集羣, 僞代碼, 審覈; text in Taiwan's forms is found too
        assert_eq!(to_taiwan("集群上的伪代码"), "叢集上的虛擬碼");
        assert_eq!(to_taiwan("集群與偽代碼經過審核"), "叢集與虛擬碼經過審核");
        // a short entry is not found across two other words
        assert_eq!(to_taiwan("目的士兵，包羅萬象"), "目的士兵，包羅萬象");
    }

    #[test]
    fn converting_twice_changes_nothing_more() {
        for s in ["我们用开源软件处理视频信息，代码放在服务器上。", "生成對抗網絡降低對標註數據的依賴。", "統計上可能不够。", "午後的風向明顯拉低溫差。", "文档里的进程与全局变量。"] {
            let once = to_taiwan(s);
            assert_eq!(to_taiwan(&once), once, "{s}");
        }
    }

    /// However a reply is cut into pieces, what is shown is the whole reply converted: a
    /// character alone (发 of 头发) or half a word (数 of 数据) is never converted by itself.
    #[test]
    fn a_reply_in_pieces_is_the_whole_reply_converted() {
        let whole = "我们把头发的数据放在文件夹里，之后再看 canopy cover 的信息：风向明显改变，网络的参数不够。\n第二行说视频的分辨率。";
        let want = to_taiwan(whole);
        assert_eq!(want, "我們把頭髮的資料放在資料夾裡，之後再看 canopy cover 的資訊：風向明顯改變，網路的參數不夠。\n第二行說影片的解析度。");
        let chars: Vec<char> = whole.chars().collect();
        for size in [1, 2, 3, 5, 7, 200] {
            let mut c = Clauses::default();
            let mut shown = String::new();
            for piece in chars.chunks(size) {
                shown.push_str(&c.push(&piece.iter().collect::<String>()));
            }
            let (rest, all) = c.finish();
            shown.push_str(&rest);
            assert_eq!(shown, want, "pieces of {size}");
            assert_eq!(all, want);
        }
        // cut at the end of a clause, the two halves convert to the same as the whole
        let (a, b) = ("午後的风向明显改變，", "之后的数据不够。");
        assert_eq!(to_taiwan(a) + &to_taiwan(b), to_taiwan(&format!("{a}{b}")));
    }

    #[test]
    fn english_latex_and_json_unchanged() {
        let s = r#"{"text": "We train ResNet-50 with $\alpha=0.1$ \cite{he2016}.", "reason": "符合 Key value"}"#;
        assert_eq!(to_taiwan(s), s);
    }
}
