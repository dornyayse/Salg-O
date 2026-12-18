/**
 * Invented course files, for exercising the importer without a course planner.
 *
 * Testing the import path otherwise means opening Purple Pen, drawing courses and
 * exporting — which nobody is going to do to check a button still works. These are IOF
 * 3.0 `CourseData` documents written by hand, and they go through exactly the same
 * `/plan` endpoint a real export does: nothing here is a shortcut past the parser or the
 * matching, so a sample that imports correctly says something true about a real file.
 *
 * They are chosen to cover the cases that actually go wrong, not to be realistic:
 * a clean export, a file with no start control marked, courses nobody was assigned to,
 * and a re-plan that renames classes. Offered to super admins only — see the note in
 * `CategoryImport`.
 */

export interface SampleCourseFile {
  id: string;
  /** Shown on the button. */
  label: string;
  /** What this one is for, so the next person knows which to reach for. */
  description: string;
  xml: string;
}

const NS = 'xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0"';

/**
 * A pseudo-random number generator with a fixed seed (mulberry32).
 *
 * Deterministic on purpose. The scatter is what makes the sample worth having — real
 * control codes are not 101, 102, 103 — but a fixture that changed on every reload would
 * mean a bug found while importing it could not be reproduced by importing it again.
 * Same file every time, and it still looks like a real export.
 */
function seededRandom(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * One control code, in the range clubs actually punch.
 *
 * Codes run 30–200 — below 30 is reserved on SPORTident hardware — but a club owns a box
 * of units it bought years ago, so the low numbers are the ones that turn up. Roughly
 * seven codes in ten come from 30–90 and the rest from the whole range, which is what a
 * real control list looks like: mostly two-digit, with a scattering of high numbers from
 * whatever was bought later.
 */
function controlCode(random: () => number): number {
  return random() < 0.7
    ? 30 + Math.floor(random() * 61) // 30–90
    : 91 + Math.floor(random() * 110); // 91–200
}

/** Classes as a club actually lists them: both sexes down the age groups, plus B classes. */
const SAMPLE_CLASSES = [
  ...[10, 12, 14, 16, 18, 20, 21, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85].flatMap((age) => [
    `M${age}`,
    `W${age}`,
  ]),
  "M21B",
  "W21B",
  "M35B",
  "W35B",
];

/**
 * A plain export: every class assigned, every course with a marked start.
 *
 * Forty classes over a dozen courses, because that is the size a real entry list is and
 * six classes never showed what a start list, a results table or the class dropdown do
 * when they are full. Classes share courses the way they do in life — the veterans and
 * the juniors run the same short course — so this also exercises the many-classes-to-one-
 * course matching rather than a tidy one-to-one.
 */
const CLEAN = (() => {
  const random = seededRandom(0x5733d);

  // Three starts, so the file needs more than one start row without needing forty. Drawn
  // from the same range as the controls, because a start *is* a control unit.
  const starts = [controlCode(random), controlCode(random), controlCode(random)];

  const courses = Array.from({ length: 12 }, (_, i) => {
    // Longest first, so course 1 is the elite course and the numbering reads the way a
    // planner would write it.
    const length = 9200 - i * 620 + Math.floor(random() * 300);
    const climb = Math.round((length / 100) * (2.8 + random() * 1.6));
    const legs = Math.max(4, Math.round(length / 700));

    // No code twice on one course: a planner would not send a runner back to a control
    // they already punched, and the results code treats a repeat as a real second visit.
    const controls: number[] = [];
    while (controls.length < legs) {
      const code = controlCode(random);
      if (!controls.includes(code)) controls.push(code);
    }

    return {
      name: `Course ${i + 1}`,
      length,
      climb,
      start: starts[Math.floor(random() * starts.length)],
      controls,
    };
  });

  // Elites on the long courses, the youngest and the oldest on the short ones, everybody
  // else in between — assigned by age rather than at random, so the file is something a
  // person could believe was planned.
  //
  // Every course is used, because this is the sample that says what a clean export looks
  // like — a course nobody runs is the *other* sample's job.
  const courseFor = (className: string) => {
    const b = className.endsWith("B");
    const age = Number(className.replace(/^[MW]/, "").replace(/B$/, ""));
    if (age === 21) return b ? courses[1] : courses[0];
    if (age === 35) return b ? courses[5] : courses[4];
    if (age === 20) return courses[2];
    if (age === 18) return courses[3];
    if (age <= 12) return courses[11];
    if (age <= 16) return courses[10];
    if (age >= 80) return courses[10];
    if (age >= 70) return courses[9];
    if (age >= 60) return courses[8];
    if (age >= 50) return courses[7];
    return courses[6];
  };

  const courseXml = courses
    .map(
      (course) => `    <Course>
      <Name>${course.name}</Name><Length>${course.length}</Length><Climb>${course.climb}</Climb>
      <CourseControl type="Start"><Control>${course.start}</Control></CourseControl>
${course.controls
  .map((code) => `      <CourseControl type="Control"><Control>${code}</Control></CourseControl>`)
  .join("\n")}
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>`,
    )
    .join("\n");

  const assignmentXml = SAMPLE_CLASSES.map(
    (className) =>
      `    <ClassCourseAssignment><ClassName>${className}</ClassName><CourseName>${courseFor(className).name}</CourseName></ClassCourseAssignment>`,
  ).join("\n");

  return `<?xml version="1.0" encoding="UTF-8"?>
<CourseData ${NS} creator="Purple Pen 3.5.1">
  <Event><Name>Sample — Kékes Spring Cup</Name></Event>
  <RaceCourseData>
${courseXml}
${assignmentXml}
  </RaceCourseData>
</CourseData>`;
})();

/**
 * Nothing marked as a start.
 *
 * Happens for real when a planner exports a course whose start is drawn as an ordinary
 * control. The importer reads the first code as the start and says so rather than
 * quietly dropping it — this is the file that makes it say so.
 */
const NO_START = `<?xml version="1.0" encoding="UTF-8"?>
<CourseData ${NS} creator="OCAD 2020">
  <Event><Name>Sample — no start marked</Name></Event>
  <RaceCourseData>
    <Course>
      <Name>Blue</Name><Length>6200</Length>
      <CourseControl type="Control"><Control>201</Control></CourseControl>
      <CourseControl type="Control"><Control>202</Control></CourseControl>
      <CourseControl type="Control"><Control>203</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <Course>
      <Name>Green</Name><Length>3900</Length>
      <CourseControl type="Control"><Control>201</Control></CourseControl>
      <CourseControl type="Control"><Control>204</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <ClassCourseAssignment><ClassName>H21</ClassName><CourseName>Blue</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>D21</ClassName><CourseName>Green</CourseName></ClassCourseAssignment>
  </RaceCourseData>
</CourseData>`;

/**
 * Courses with no class assigned to them.
 *
 * Small events routinely name a course the way they name the class that runs it and
 * assign nothing at all, so an unclaimed course is offered under its own name. Here
 * "Open" and "Beginners" have no assignment and should still appear.
 */
const UNASSIGNED = `<?xml version="1.0" encoding="UTF-8"?>
<CourseData ${NS} creator="Purple Pen 3.5.1">
  <Event><Name>Sample — unassigned courses</Name></Event>
  <RaceCourseData>
    <Course>
      <Name>Elite</Name><Length>9100</Length><Climb>400</Climb>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>301</Control></CourseControl>
      <CourseControl type="Control"><Control>302</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <Course>
      <Name>Open</Name><Length>4200</Length>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>303</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <Course>
      <Name>Beginners</Name><Length>1800</Length>
      <CourseControl type="Start"><Control>S2</Control></CourseControl>
      <CourseControl type="Control"><Control>304</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <ClassCourseAssignment><ClassName>M21E</ClassName><CourseName>Elite</CourseName></ClassCourseAssignment>
  </RaceCourseData>
</CourseData>`;

/**
 * The same classes as {@link CLEAN}, re-planned.
 *
 * Import this after the clean one: the class names match, so every row should say
 * "update" rather than "new", the courses and lengths should change, and anything the
 * importer knows nothing about — vacant places above all — should survive.
 */
const REPLAN = `<?xml version="1.0" encoding="UTF-8"?>
<CourseData ${NS} creator="Purple Pen 3.5.1">
  <Event><Name>Sample — Kékes Spring Cup (re-planned)</Name></Event>
  <RaceCourseData>
    <Course>
      <Name>Long v2</Name><Length>7800</Length><Climb>290</Climb>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>111</Control></CourseControl>
      <CourseControl type="Control"><Control>112</Control></CourseControl>
      <CourseControl type="Control"><Control>113</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <Course>
      <Name>Middle v2</Name><Length>4700</Length><Climb>150</Climb>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>111</Control></CourseControl>
      <CourseControl type="Control"><Control>114</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
    <ClassCourseAssignment><ClassName>M21</ClassName><CourseName>Long v2</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>W21</ClassName><CourseName>Middle v2</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>M35</ClassName><CourseName>Middle v2</CourseName></ClassCourseAssignment>
    <ClassCourseAssignment><ClassName>W35</ClassName><CourseName>Middle v2</CourseName></ClassCourseAssignment>
  </RaceCourseData>
</CourseData>`;

/** Deliberately not valid, to check the error path is reported rather than swallowed. */
const BROKEN = `<?xml version="1.0" encoding="UTF-8"?>
<html><body><p>This is not a course file.</p></body></html>`;

export const SAMPLE_COURSE_FILES: SampleCourseFile[] = [
  {
    id: "clean",
    label: "Forty classes",
    description:
      "A plain Purple Pen export at the size of a real race: forty classes over twelve courses, three starts, every class assigned.",
    xml: CLEAN,
  },
  {
    id: "replan",
    label: "Re-plan",
    description:
      "The same class names with new courses — import after “Forty classes” to see updates rather than duplicates.",
    xml: REPLAN,
  },
  {
    id: "no-start",
    label: "No start marked",
    description: "No course marks a start, so the first control is read as one and flagged.",
    xml: NO_START,
  },
  {
    id: "unassigned",
    label: "Unassigned courses",
    description: "Two courses nobody was assigned to, offered under their own names.",
    xml: UNASSIGNED,
  },
  {
    id: "broken",
    label: "Not a course file",
    description: "Checks that a file the parser rejects is reported instead of failing quietly.",
    xml: BROKEN,
  },
];
