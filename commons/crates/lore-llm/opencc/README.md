# OpenCC dictionaries

`STCharacters.txt` and `TWPhrases.txt` are copied unchanged from
[OpenCC](https://github.com/BYVoid/OpenCC) (Apache-2.0), as shipped with the
`ferrous-opencc` crate. `src/zhtw.rs` reads them to tell a Simplified character
from one that is already Traditional, and to put Taiwan's words in place of the
mainland's.

Lore's own entries are not here: `../zhtw-words.txt`.
