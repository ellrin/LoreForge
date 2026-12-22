<p align="center">
  <img src="apps/desktop/icons/logo.svg" alt="L-Course" width="120">
</p>

<h1 align="center">L-Course</h1>

<p align="center">
  <b>A small 3D academy that teaches a field from its reviews and newest papers.</b><br>
  <sub>Part of <a href="../README.md">LoreForge</a> · local-first · interface in Traditional Chinese</sub>
</p>

<p align="center"><img src="../docs/assets/readme/divider.svg" alt="" width="100%"></p>

## Features

- **A field becomes a course**: pick one to three review papers, get a five-act syllabus, approve it; it is a street on the map.
- **Lessons with sources**: how the idea came about, what it changed, what is still open. A claim links to its page in L-Reader; without a source it is marked as the teacher's addition.
- **Guess, then hear the answer**; find the cause of a fault yourself; tell Echo what you learned in your own words.
- **Review by walking**: a hall goes dark when something learned there is due, and lights up when you still know it.
- **New papers find their street**: at most three are lit; the rest wait in the archive. Paste a link, drop a PDF, or name a topic.
- **Your study**: notes of every lesson on the shelf, what is due on the wall, Echo to listen.

## Run

```sh
cd web && npm install && npm run build && cd ..
cargo run -p crs-server                    # http://127.0.0.1:7910
../scripts/install-apps.sh L-Course        # the Mac app
```

## With the other apps

| App | What passes between them |
| --- | --- |
| L-Brain | every concept becomes a card; L-Brain alone decides when it is reviewed |
| L-Reader | 「送到 L-Course」 puts a paper on its street; sources open at the page |
| L-Chron | study plan, and the time a lesson really took |
| L-Deck | today's step, how many concepts to review, at most one new paper |
| L-Council | reviews a syllabus before you approve it |
| L-Paper | turns a course into a book outline |

## Your data

- Progress, courses, papers and notes: `private/LoreCourse/`. Review dates live in L-Brain.
- `packs/` holds one short example course. Your own courses go in `private/LoreCourse/packs/` (same layout); when that folder has an `index.json`, it is used instead.
- Looking for papers and writing lessons need the network and a model; everything already on a street works without them.

What was tested, and how: [`docs/testing.md`](docs/testing.md) (繁體中文)

## Development notes

Developed by ellrin together with AI: Claude (Anthropic) for the code, Astra for the first front end and the art, and Neon for the architecture, lesson design and UI review.
