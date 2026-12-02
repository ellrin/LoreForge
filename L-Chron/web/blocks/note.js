// note: plain text.
ChronBlocks.add("note", { render(el, block) { el.innerHTML = `<div class="digest">${ChronBlocks.util.esc(block.text)}</div>`; } });
