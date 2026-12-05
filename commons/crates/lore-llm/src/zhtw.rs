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
//!    damages it: 風向明顯 → 風嚮明顯, because the table knows 向明 → 嚮明 and
//!    not where a word ends; see [`traditional_run`].)
//! 2. Taiwan's words for the mainland's (資料, 網路, 影片, 資訊, 程式碼), from
//!    OpenCC's Taiwan phrase table, the longest word at each place; [`OURS`]
//!    are the entries that differ from it. A word counts only where it begins
//!    and ends with words of the sentence (jieba's segmentation): 變量 → 變數,
//!    but 改變量測 is 改變 and 量測 and stays, as do 可能性能夠, 心智能力, 包羅萬象.
//! 3. Taiwan's forms of a character (裏 → 裡, 爲 → 為).
//!
//! A reply that comes in pieces goes through [`Clauses`], never piece by
//! piece: a word cut in two (数 then 据) is in no table.
//!
//! Known cost: a family name that is also a Simplified form (余, 范, 朴) is
//! read as the Simplified one unless a phrase says otherwise; and where jieba
//! cuts a sentence wrongly a word of the table is still found across two
//! others (it is taught the words `zhtw-words.txt` names).

use ferrous_opencc::{OpenCC, config::BuiltinConfig};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// Lore's own dictionary, shared by every app: the entries that differ from OpenCC's Taiwan
/// phrase table and the Taiwan words the segmenter is taught (`zhtw-words.txt` says how it
/// is written).
const OURS: &str = include_str!("../zhtw-words.txt");

/// `word → written` of [`OURS`].
fn ours() -> impl Iterator<Item = (&'static str, &'static str)> {
    rows(OURS).filter_map(|(k, forms)| Some((k, *forms.first()?)))
}

/// A character the phrase table would rewrite that is Taiwan's own writing as it stands
/// (平台, 了解, 家具, 折合, 朱紅, 托著): (written, the table's answer).
const AS_WRITTEN: &[(char, char)] = &[('台', '臺'), ('了', '瞭'), ('家', '傢'), ('折', '摺'), ('朱', '硃'), ('托', '託')];

/// How often jieba is told Taiwan's own words occur: the words the table writes (程式, 介面,
/// 記憶體) and the words [`OURS`] names. Its word list, made from the mainland's writing, has them
/// rarely or not at all: without them 寫進程式 is cut 寫 / 進程 / 式.
const TAIWAN_WORD_FREQ: usize = 20000;

/// OpenCC's Simplified → Traditional characters: `key<TAB>candidates…`.
const ST_CHARACTERS: &str = include_str!("../opencc/STCharacters.txt");
/// OpenCC's mainland → Taiwan words: `key<TAB>candidates…` (the first is used).
const TW_PHRASES: &str = include_str!("../opencc/TWPhrases.txt");

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}')
}

struct Tables {
    words_of: jieba_rs::Jieba,
    simplify: OpenCC,
    s2t: OpenCC,
    variants: OpenCC,
    /// Every character that stands for another in Simplified text: only Simplified (够, 们, 这)
    /// or also a Traditional character of its own (后, 里, 干).
    may_be_simplified: HashSet<char>,
    only_simplified: HashSet<char>,
    /// Also Traditional, but in Simplified text mostly another character (后 → 後, 于 → 於):
    /// OpenCC lists that other one first.
    mostly_simplified: HashSet<char>,
    /// A word → what is written for it; the first characters of the words; the longest word.
    words: HashMap<Vec<char>, String>,
    firsts: HashSet<char>,
    longest: usize,
}

fn rows(table: &'static str) -> impl Iterator<Item = (&'static str, Vec<&'static str>)> {
    table.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| match l.split_once('\t') {
        Some((key, values)) => (key, values.split_whitespace().collect()),
        None => (l, Vec::new()),
    })
}

fn tables() -> Option<&'static Tables> {
    static T: OnceLock<Option<Tables>> = OnceLock::new();
    T.get_or_init(|| {
        let one = |s: &str| {
            let mut it = s.chars();
            it.next().filter(|_| it.next().is_none())
        };
        let (mut may_be_simplified, mut only_simplified, mut mostly_simplified) = (HashSet::new(), HashSet::new(), HashSet::new());
        for (key, forms) in rows(ST_CHARACTERS) {
            let Some(k) = one(key) else { continue };
            may_be_simplified.insert(k);
            if !forms.iter().any(|f| *f == key) {
                only_simplified.insert(k);
            } else if forms.first() != Some(&key) {
                mostly_simplified.insert(k);
            }
        }
        let variants = OpenCC::from_config(BuiltinConfig::T2tw).ok()?;
        // a word is found in OpenCC's writing (集羣, 審覈) and in Taiwan's (集群, 審核)
        let mut words = HashMap::new();
        let table = rows(TW_PHRASES).filter_map(|(k, forms)| Some((k, *forms.first()?)));
        for (key, word) in table.chain(ours()) {
            for k in [key.to_string(), variants.convert(key)] {
                words.insert(k.chars().collect::<Vec<char>>(), word.to_string());
            }
        }
        let firsts = words.keys().filter_map(|k| k.first().copied()).collect();
        let longest = words.keys().map(Vec::len).max().unwrap_or(0);
        let simplify = OpenCC::from_config(BuiltinConfig::T2s).ok()?;
        let mut words_of = jieba_rs::Jieba::new();
        // the words OpenCC's table and ours write in place of another (程式 for 程序, also where
        // ours leaves 程序 as it is), not the words that only stand for themselves
        let written = rows(TW_PHRASES).filter_map(|(k, forms)| Some((k, *forms.first()?))).chain(ours()).filter(|(k, w)| k != w).map(|(_, w)| w);
        let taught = rows(OURS).filter(|(_, forms)| forms.is_empty()).map(|(k, _)| k);
        let own: HashSet<String> = written.chain(taught).filter(|w| w.chars().count() > 1 && w.chars().all(is_cjk)).map(|w| simplify.convert(w)).collect();
        for word in own {
            words_of.add_word(&word, Some(TAIWAN_WORD_FREQ), None);
        }
        Some(Tables {
            words_of,
            simplify,
            s2t: OpenCC::from_config(BuiltinConfig::S2t).ok()?,
            variants,
            may_be_simplified,
            only_simplified,
            mostly_simplified,
            words,
            firsts,
            longest,
        })
    })
    .as_ref()
}

/// One run of Chinese characters with what is Simplified in it made Traditional.
///
/// The run is written in Simplified and read twice by OpenCC's table: as a whole, and word by
/// word (jieba's words). The table matches from the left without knowing where words end, so
/// read as a whole it finds 向明 in 风向明显 and 内核 in 国内核准; read word by word it misses a
/// phrase of several words. A character that is only Simplified (够) takes the answer of its
/// word, and so does every other one in a run that has such a character (关系 → 關係). In a
/// run without any, a character that is also Traditional as it stands changes only when it is
/// mostly a Simplified one (后, 于, 并) and both readings agree; 布, 回, 念, 向 stay.
fn traditional_run(t: &Tables, run: &[char]) -> String {
    let same: String = run.iter().collect();
    if !run.iter().any(|c| t.may_be_simplified.contains(c)) {
        return same;
    }
    let simplified = t.simplify.convert(&same);
    let whole: Vec<char> = t.s2t.convert(&simplified).chars().collect();
    if simplified.chars().count() != run.len() || whole.len() != run.len() {
        // no place by place answer: the table as it is, and only when something must change
        return if run.iter().any(|c| t.only_simplified.contains(c)) { t.s2t.convert(&same) } else { same };
    }
    // the answer word by word, and whether the place is in a word of several characters
    let mut by_word: Vec<(char, bool)> = whole.iter().map(|c| (*c, false)).collect();
    for word in t.words_of.cut(&simplified, false) {
        let turned: Vec<char> = t.s2t.convert(word.word).chars().collect();
        if word.end > run.len() || turned.len() != word.end - word.start {
            continue;
        }
        for (k, x) in turned.into_iter().enumerate() {
            by_word[word.start + k] = (x, word.end - word.start > 1);
        }
    }
    let simplified_run = run.iter().any(|c| t.only_simplified.contains(c));
    let place = |i: usize, c: char| -> char {
        let (a, (b, in_word)) = (whole[i], by_word[i]);
        let of_word = if in_word { b } else { a };
        if t.only_simplified.contains(&c) {
            return of_word;
        }
        if !t.may_be_simplified.contains(&c) {
            return c;
        }
        let to = if simplified_run {
            of_word
        } else if t.mostly_simplified.contains(&c) && a == b {
            a
        } else {
            c
        };
        if AS_WRITTEN.contains(&(c, to)) { c } else { to }
    };
    run.iter().enumerate().map(|(i, c)| place(i, *c)).collect()
}

/// Where the words of a run of Chinese begin and end: `[i]` is true when a word begins at
/// character `i` (and at the end of the run). The run is read in Simplified, which is what
/// jieba's word list is written in; a run that cannot be placed character by character has a
/// border everywhere.
fn borders(t: &Tables, run: &[char]) -> Vec<bool> {
    let simplified = t.simplify.convert(&run.iter().collect::<String>());
    if simplified.chars().count() != run.len() {
        return vec![true; run.len() + 1];
    }
    let mut at = vec![false; run.len() + 1];
    at[0] = true;
    for word in t.words_of.cut(&simplified, false) {
        at[word.end.min(run.len())] = true;
    }
    at
}

/// Taiwan's words in place of the mainland's: at each place the longest word of the table that
/// begins and ends where words of the sentence do.
fn taiwan_words(t: &Tables, text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    // the run of Chinese the place is in: (start, end, its borders once a word was found in it)
    let mut run: (usize, usize, Option<Vec<bool>>) = (0, 0, None);
    let mut i = 0;
    while i < chars.len() {
        if is_cjk(chars[i]) && i >= run.1 {
            run = (i, (i..chars.len()).find(|j| !is_cjk(chars[*j])).unwrap_or(chars.len()), None);
        }
        let mut hit = None;
        if t.firsts.contains(&chars[i]) {
            for n in (1..=t.longest.min(chars.len() - i)).rev() {
                let Some(word) = t.words.get(&chars[i..i + n]) else { continue };
                // a word with a letter in it (U盤) stands by itself; one of Chinese is checked
                if chars[i..i + n].iter().all(|c| is_cjk(*c)) {
                    let at = run.2.get_or_insert_with(|| borders(t, &chars[run.0..run.1]));
                    if !(at[i - run.0] && at[i + n - run.0]) {
                        continue;
                    }
                }
                hit = Some((n, word));
                break;
            }
        }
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
        assert_eq!(to_taiwan("委托制作，关系不大。"), "委託製作，關係不大。");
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
            "累積分布的回流，念完之後，托著球的地方，國內核准的藥物，不寫進程式。",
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
    }

    /// A word of the table counts only where words of the sentence begin and end: 變量 is in
    /// 改變量測 only for the eye.
    #[test]
    fn a_word_found_across_two_other_words_is_left() {
        for s in [
            "不一定改變量測結果的變異",
            "目的士兵，包羅萬象",
            "這個可能性能夠解釋，心智能力與其實時間無關",
            "如圖標示的位置，收集成果之後，國內核准的藥物",
            "多數組別的病人，體內置入的支架，看第二批量測的結果",
        ] {
            assert_eq!(to_taiwan(s), s);
        }
        // the same words, standing as words, are replaced
        assert_eq!(to_taiwan("這個變量的性能與智能，圖標在內核裡，實時顯示數組"), "這個變數的效能與智慧，圖示在核心裡，即時顯示陣列");
        assert_eq!(to_taiwan("变量的数据在线更新"), "變數的資料線上更新");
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
