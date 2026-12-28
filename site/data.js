// What the page says. Change a text, a link or a function here; nothing else needs editing.
// kinds of link: the colour says what travels along it. Yellow is kept for the journey, so the eye has one line to follow
const KINDS = {
  know:  { name: "Knowledge", color: "#22E6FF" },
  docs:  { name: "Papers", color: "#FF4FB0" },
  work:  { name: "Results", color: "#3DFFA8" },
  help:  { name: "L-Echo", color: "#A78BFF" },
};
const APPS = {
  brain: { c: "#22E6FF", line: "What you know, kept as cards you never quite forget." },
  reader: { c: "#FF4FD8", line: "Read a paper and see what you do not know yet." },
  course: { c: "#A3FF12", line: "Learn a field as a small academy, built from its papers." },
  echo: { c: "#8FF3FF", line: "A study partner in the corner of your desktop." },
  lab: { c: "#FF4468", line: "Every run, number and table in one place." },
  council: { c: "#E4E9FF", line: "A round table of AI experts for your question." },
  chron: { c: "#5B97FF", line: "What you did, and how far you are." },
  paper: { c: "#19FFB2", line: "Write LaTeX directly on the typeset page." },
  slide: { c: "#FF8A3D", line: "Turn a paper into a deck without breaking a slide." },
  shelf: { c: "#B768FF", line: "Find any file by what you remember of it." },
  deck: { c: "#FFE14A", line: "Your desktop as a board of live widgets." },
};
for (const k in APPS) APPS[k].name = "L-" + k[0].toUpperCase() + k.slice(1);
// [from, to, kind, what happens]
const LINKS = [
  ["brain","reader","know","L-Reader checks a paper's terms against your cards and marks the ones you do not know."],
  ["reader","brain","know","New terms and reading notes go from the paper into L-Brain."],
  ["brain","echo","know","L-Echo answers and quizzes you from your cards."],
  ["echo","brain","know","A conversation becomes draft cards. They wait in L-Brain until you confirm them."],
  ["course","brain","know","What a lesson taught becomes cards, and L-Brain decides when to review them."],
  ["council","brain","know","A term that came up in a meeting becomes a draft card, once you agree."],
  ["brain","paper","know","Your cards on the terms at hand are given to a draft as background, never as a source of claims."],
  ["brain","slide","know","Terms you do not know are marked while a paper becomes a deck."],
  ["brain","deck","know","Cards that are due appear on your desktop."],
  ["reader","paper","docs","Quotes you saved while reading can be cited, with their page."],
  ["reader","slide","docs","A paper you are reading becomes a report deck."],
  ["reader","course","docs","A paper becomes a lesson in the course it belongs to."],
  ["paper","slide","docs","The paper you wrote becomes a deck."],
  ["course","paper","docs","A finished course becomes the outline of a book or review."],
  ["echo","paper","docs","A conversation is saved as a LaTeX note."],
  ["council","paper","docs","The experts propose a rewrite of a paragraph. It is applied after you agree."],
  ["council","reader","docs","Papers found for a meeting go to your library."],
  ["shelf","reader","docs","Opens a PDF you found."],
  ["shelf","paper","docs","Opens a Word or LaTeX file you found."],
  ["shelf","slide","docs","Opens a deck you found."],
  ["echo","chron","work","An idea you talked over becomes a research with a question and dates."],
  ["lab","paper","work","The experiment record is loaded into a draft, so the numbers are never retyped."],
  ["lab","slide","work","A deck is made from the experiment record, and its numbers are checked."],
  ["chron","brain","work","L-Brain reads the research and lists the concepts it needs, sorted by what you know."],
  ["lab","chron","work","Milestones and scores are written to the project."],
  ["council","chron","work","The decisions you tick are kept with the research."],
  ["council","lab","work","A meeting's plan starts a new study."],
  ["course","chron","work","A course becomes a study plan with dates."],
  ["course","council","work","The experts look at a syllabus before you approve it."],
  ["paper","chron","work","Reports how far each section is."],
  ["chron","deck","work","Shows on the desktop where each research stands."],
  ["course","deck","work","Shows the next lesson on the desktop."],
  ["lab","deck","work","Shows running jobs on the desktop."],
  ["echo","reader","help","Ask about the page or the sentence you selected. The answer stays with the paper."],
  ["echo","paper","help","Polishes the text you selected. You see the difference first."],
  ["echo","slide","help","Tell it what to change on a page. It is applied when you agree."],
  ["echo","council","help","Talk to L-Echo during a meeting, and share what it says with the table."],
  ["echo","shelf","help","Describe a file and L-Echo finds it through L-Shelf."],
];
// The first is the main one, with every app; the others are small things done day to day.
// recommended ways to use several apps together; via = the link this step travels, [from,to,kind]
const FLOWS = [
  { id:"all", name:"The whole journey", line:"From a loose idea to the talk, with all eleven apps.", steps:[
    ["echo","Talk the idea over."],
    ["chron","It becomes a question with dates.",["echo","chron","work"]],
    ["brain","See what you already know, and what is missing.",["chron","brain","work"]],
    ["shelf","Find the files you already have."],
    ["reader","Read the papers.",["shelf","reader","docs"]],
    ["course","Learn what is new to you.",["reader","course","docs"]],
    ["council","Argue the plan out with experts."],
    ["lab","Run the experiments.",["council","lab","work"]],
    ["deck","Watch the runs from your desktop.",["lab","deck","work"]],
    ["paper","Load the results and write the paper.",["lab","paper","work"]],
    ["slide","Turn it into a deck, and give the talk.",["paper","slide","docs"]] ]},
  { id:"idea", name:"Sort out an idea", line:"From a loose idea to a plan, papers and a course.", steps:[
    ["echo","Talk the idea over."],
    ["chron","It becomes a question with dates.",["echo","chron","work"]],
    ["brain","See which concepts you already know."],
    ["reader","Find papers for the rest.",["brain","reader","know"]],
    ["course","Get a course on what is new to you.",["reader","course","docs"]] ]},
  { id:"publish", name:"Write up results", line:"The same numbers from the run to the last slide.", steps:[
    ["lab","Run the experiment and compare."],
    ["paper","Load the record and write.",["lab","paper","work"]],
    ["slide","Turn the paper into a deck.",["paper","slide","docs"]],
    ["echo","Fix a page by saying what to change.",["echo","slide","help"]] ]},
  { id:"lecture", name:"Follow a lecture", line:"Hold a meeting with experts while you listen.", steps:[
    ["council","Put the slides up and ask the experts as you listen. The scribe keeps the notes."],
    ["brain","Keep a new term as a card.",["council","brain","know"]],
    ["echo","Let L-Echo quiz you on it later.",["brain","echo","know"]] ]},
  { id:"remember", name:"Read a paper", line:"What you read today is still there next month.", steps:[
    ["reader","Read. Unknown terms are marked."],
    ["brain","Keep the new ones as cards.",["reader","brain","know"]],
    ["deck","Due cards appear on the desktop.",["brain","deck","know"]],
    ["echo","Or let L-Echo quiz you.",["brain","echo","know"]] ]},
  { id:"review", name:"Learn a field", line:"Study it first, then write the review.", steps:[
    ["reader","Collect the papers."],
    ["course","Take them as lessons.",["reader","course","docs"]],
    ["brain","Review what you learned.",["course","brain","know"]],
    ["paper","Turn the course into a review.",["course","paper","docs"]] ]},
  { id:"find", name:"Find a file", line:"Describe it and carry on where you stopped.", steps:[
    ["echo","Say what you remember about it."],
    ["shelf","L-Shelf finds it.",["echo","shelf","help"]],
    ["slide","It opens in the right app.",["shelf","slide","docs"]] ]},
];
// the letters of the app names, as strokes in a box 6 high: [path, advance]
const GLYPH = {"L": ["M0 0V6H3.7", 5.2], "-": ["M.2 3H2.2", 3.9], "E": ["M3.8 0H0V6H3.8M0 3H3.1", 5.3], "C": ["M4 0H1.3L0 1.3V6H4", 5.5], "H": ["M0 0V6M4 0V6M0 3H4", 5.5], "O": ["M1.3 0H4V4.7L2.7 6H0V1.3Z", 5.5], "R": ["M0 6V0H4V2.3L3 3.5H0M1.9 3.5L4 6", 5.5], "N": ["M0 6V0L4 6V0", 5.5], "U": ["M0 0V4.7L1.3 6H4V0", 5.5], "I": ["M.1 0V6", 1.7], "S": ["M4 0H1.2L0 1.2V3H4V4.8L2.8 6H0", 5.5], "F": ["M3.8 0H0V6M0 3H3.1", 5.5], "A": ["M0 6V1.4L1.4 0H4V6M0 3.7H4", 5.5], "D": ["M0 0H2.7L4 1.3V4.7L2.7 6H0Z", 5.5], "B": ["M0 0H3L4 1V2.2L3.2 3H0M3.2 3L4 3.8V5L3 6H0V0", 5.5], "P": ["M0 6V0H4V2.3L3 3.5H0", 5.5], "K": ["M0 0V6M4 0L1 3L4 6M0 3H1", 5.5], "Y": ["M0 0V1.6L2 3.3L4 1.6V0M2 3.3V6", 5.5], "W": ["M0 0V6L2.5 3.3L5 6V0", 6.5], "G": ["M4 0H1.3L0 1.3V6H4V3.1H2.1", 5.5]};
