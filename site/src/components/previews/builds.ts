import examples from '../../../scripts/demo-search-examples.json';

const delivery = [
  { time: '06:00', body: 'The CI workflow failed on main again.', run: 103 },
  { time: '03:00', body: 'The CI workflow failed on main.', run: 102 },
];

const example = examples.find(({ id }) => id === 'builds');
if (example?.subjects.length !== delivery.length) throw new Error('Expected two build notices in the demo mailbox');
export const { query, subjects } = example;

export const builds = delivery.map((message, i) => {
  const subject = subjects[i];
  const commit = subject?.match(/\(([a-f0-9]+)\)$/)?.[1];
  if (!commit) throw new Error('Expected a commit in the sample build notice');
  return { ...message, subject, commit, url: `https://github.com/acme/api/actions/runs/${message.run}` };
});
