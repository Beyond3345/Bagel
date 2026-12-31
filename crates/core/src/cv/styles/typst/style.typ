// Bagel's plain style: one column, the side column printed after the main one.
// cv.json is rewritten on every export; this file is yours.
#let cv = json("cv.json")

#let setup(body) = {
  set page(paper: "a4", margin: 18mm)
  // No font list: Typst falls back to a system font for Chinese text.
  set text(size: 10pt)
  set par(spacing: 0.6em)
  body
}

#let letterhead-text() = {
  text(size: 18pt, weight: "bold", cv.name)
  if cv.name_alt != none { h(0.8em); text(size: 15pt, cv.name_alt) }
  parbreak()
  if cv.headline != none { cv.headline; parbreak() }
  text(size: 9pt, cv.contacts.map(c => box(link(c.url, c.text))).join(h(1.2em)))
  parbreak()
  if cv.summary != none { cv.summary; parbreak() }
}

#let letterhead() = {
  if cv.photo != none {
    // the text keeps to the width that the photo leaves
    grid(columns: (1fr, auto), column-gutter: 6mm,
      letterhead-text(),
      box(width: auto, image(cv.photo, height: 24mm)))
  } else { letterhead-text() }
}

#let when(e) = {
  if e.links.len() > 0 { e.links.map(l => link(l.url, l.label)).join(", ") }
  else if e.dates != none { e.dates }
}

#let record(e) = {
  grid(columns: (1fr, auto), strong(e.title), text(size: 9pt, when(e)))
  if e.place != none { e.place; parbreak() }
  for line in e.lines [- #line \ ]
  for r in e.roles {
    grid(columns: (1fr, auto), strong(r.title), text(size: 9pt, when(r)))
    for line in r.lines [- #line \ ]
  }
}

#let section(s) = {
  v(0.8em)
  text(size: 12pt, weight: "bold", s.title)
  parbreak()
  for e in s.entries { record(e); v(0.3em) }
  for k in s.skills {
    if k.rating != none {
      grid(columns: (1fr, auto), k.name, [#k.rating/10])
      if k.note != none { text(size: 9pt, k.note); parbreak() }
    }
    else { strong(k.name); if k.note != none { h(1em); k.note }; parbreak() }
  }
}

#let cv-body() = {
  letterhead()
  for s in cv.main { section(s) }
  for s in cv.side { section(s) }
}

#let letter-body() = {
  letterhead()
  v(1em)
  set par(spacing: 1.2em)
  if cv.letter != none {
    cv.letter.date
    parbreak()
    cv.letter.recipient.join(linebreak())
    parbreak()
    strong(cv.letter.subject)
    parbreak()
  }
  include "letter-body.typ"
}
