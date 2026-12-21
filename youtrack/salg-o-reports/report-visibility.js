/**
 * A report is the team's until it is approved.
 *
 * Salg-O's form (steel_event/src/feedback.rs) creates a ticket with `Report: Submitted`,
 * visible to the team only, with a placeholder for its title and description: what the
 * reporter wrote is in a comment only the team sees, because a ticket's history is as public
 * as the ticket and would show the original under whatever replaced it.
 *
 *  - Submitted or Rejected: visible to the team and nobody else, whatever anybody sets.
 *  - Approved: refused until somebody has written the public title and description; then
 *    visible to everybody. The comment, the attachments and the reporter's email keep their
 *    own restriction.
 *
 * The words below are the form's own (feedback.rs, PLACEHOLDER_*): change both or neither.
 */
const entities = require('@jetbrains/youtrack-scripting-api/entities');
const workflow = require('@jetbrains/youtrack-scripting-api/workflow');

const PLACEHOLDER_SUMMARY = 'Report awaiting review';
const PLACEHOLDER_DESCRIPTION = 'Awaiting review.';

exports.rule = entities.Issue.onChange({
  title: 'A report is the team\'s until it is approved',
  guard: (ctx) => !!ctx.issue.fields.Report,
  action: (ctx) => {
    const issue = ctx.issue;
    const review = issue.fields.Report.name;
    if (review === ctx.Report.Approved.name) {
      if (!issue.fields.isChanged(ctx.Report)) {
        return;
      }
      const summary = (issue.summary || '').trim();
      const description = (issue.description || '').trim();
      workflow.check(
        summary.length > 0 && summary.indexOf(PLACEHOLDER_SUMMARY) !== 0,
        'Write the public title first: this one is the placeholder, and the ticket becomes public as it stands.'
      );
      workflow.check(
        description.length > 0 && description !== PLACEHOLDER_DESCRIPTION,
        'Write the public description first: what the reporter wrote stays in the team\'s comment.'
      );
      issue.permittedGroups.clear();
      issue.permittedUsers.clear();
      return;
    }
    // Submitted, Rejected: the team's and nobody else's.
    const onlyTheTeam = issue.permittedUsers.isEmpty() && issue.permittedGroups.size === 1 && issue.permittedGroups.has(ctx.team);
    if (!onlyTheTeam) {
      issue.permittedGroups.clear();
      issue.permittedUsers.clear();
      issue.permittedGroups.add(ctx.team);
    }
  },
  requirements: {
    Report: {
      type: entities.EnumField.fieldType,
      Submitted: {},
      Approved: {},
      Rejected: {}
    },
    team: {
      type: entities.UserGroup,
      name: 'Salg-O Team'
    }
  }
});
