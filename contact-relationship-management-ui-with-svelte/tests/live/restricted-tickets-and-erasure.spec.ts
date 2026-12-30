// Restricted-ticket handover (CRM-T326) and contact erasure (CRM-T325) driven
// through the browser against a running service (CRM-T334).
// Run with `pnpm test:live` against a development or release-candidate stack
// (`CONTACT_RELATIONSHIP_MANAGEMENT_API_URL`, default `http://localhost:5160`).

import { expect, test, type APIRequestContext } from "@playwright/test";

const API =
  process.env.CONTACT_RELATIONSHIP_MANAGEMENT_API_URL ??
  "http://localhost:5160";

async function create(request: APIRequestContext, path: string, data: unknown) {
  const response = await request.post(`${API}/api/${path}`, { data });
  expect(response.ok(), `${path}: ${response.status()}`).toBeTruthy();
  return (await response.json()) as { pid: string };
}

test.beforeEach(async ({ context }) => {
  await context.addCookies([
    {
      name: "__Host-mxi_session",
      value: "live-test",
      domain: "localhost",
      path: "/",
      secure: true,
    },
  ]);
});

test("a restricted ticket is handed over to another team and its movement history is recorded (CRM-T326)", async ({
  page,
  request,
}) => {
  const stamp = Date.now().toString(36);
  const contact = await create(request, "contacts", {
    person_ref: `person:${crypto.randomUUID()}`,
    display_name: `Restricted Contact ${stamp}`,
  });
  const title = `Restricted Intake ${stamp}`;
  const ticket = await create(request, "tickets", {
    contact_pid: contact.pid,
    title,
    priority: "high",
    channel: "email",
    team: "alpha",
  });

  await page.goto("/tickets");
  await page.getByText(title).click();
  await expect(page.getByTestId("ticket-assignee")).toContainText("alpha");

  await page.getByTestId("ticket-handover").click();
  await expect(page.getByTestId("ticket-handover-form")).toBeVisible();
  await page.getByTestId("ticket-handover-team").fill("beta");
  const reason = `Safeguarding handover to Team Beta (${stamp})`;
  await page.getByTestId("ticket-handover-reason").fill(reason);
  await page.getByTestId("ticket-handover-confirm").click();

  await expect(page.getByTestId("ticket-assignee")).toContainText("beta");
  await expect(page.getByTestId("ticket-movements")).toContainText(reason);

  const detail = await request.get(`${API}/api/tickets/${ticket.pid}`);
  expect(detail.ok(), `ticket detail: ${detail.status()}`).toBeTruthy();
  const body = (await detail.json()) as {
    ticket: { team: string | null };
    movements: { reason: string }[];
  };
  expect(body.ticket.team).toBe("beta");
  expect(body.movements.some((m) => m.reason === reason)).toBe(true);
});

test("contact erasure is blocked by an open ticket and scrubs contact, closed ticket title, and ticket activity once closed (CRM-T325)", async ({
  page,
  request,
}) => {
  const stamp = Date.now().toString(36);
  const contactMarker = `LiveEraseContact${stamp}`;
  const ticketMarker = `LiveEraseTicket${stamp}`;
  const activityMarker = `LiveEraseActivity${stamp}`;

  const contact = await create(request, "contacts", {
    person_ref: `person:${crypto.randomUUID()}`,
    display_name: contactMarker,
  });
  const ticket = await create(request, "tickets", {
    contact_pid: contact.pid,
    title: ticketMarker,
    priority: "normal",
    channel: "web",
  });
  await create(request, "activities", {
    subject_kind: "ticket",
    subject_pid: ticket.pid,
    kind: "note",
    summary: activityMarker,
  });

  await page.goto(`/contacts/${contact.pid}`);
  await expect(page.getByTestId("subject-access")).toHaveAttribute(
    "href",
    `/api/proxy/contacts/${contact.pid}/subject-access`,
  );

  // While the ticket is still open, the service refuses erasure (422).
  const blocked = await request.post(
    `${API}/api/contacts/${contact.pid}/erase`,
  );
  expect(blocked.status()).toBe(422);

  // Resolve and close the ticket so erasure is allowed.
  for (const to of ["resolved", "closed"]) {
    const moved = await request.post(
      `${API}/api/tickets/${ticket.pid}/status`,
      { data: { to } },
    );
    expect(moved.ok(), `status ${to}: ${moved.status()}`).toBeTruthy();
  }

  await page.reload();
  const eraseButton = page.getByTestId("erase");
  await expect(eraseButton).toBeEnabled();
  page.once("dialog", (dialog) => void dialog.accept());
  await eraseButton.click();
  await expect(page).toHaveURL(/\/contacts$/);

  // Verify the contact is gone and closed ticket title + ticket activity are scrubbed.
  const afterContact = await request.get(`${API}/api/contacts/${contact.pid}`);
  expect(afterContact.status()).toBe(404);

  const afterTicket = await request.get(`${API}/api/tickets/${ticket.pid}`);
  expect(
    afterTicket.ok(),
    `ticket after: ${afterTicket.status()}`,
  ).toBeTruthy();
  const ticketText = await afterTicket.text();
  expect(ticketText).not.toContain(ticketMarker);
  expect(ticketText).not.toContain(activityMarker);

  for (const marker of [contactMarker, ticketMarker]) {
    const search = await request.get(
      `${API}/api/search?q=${encodeURIComponent(marker)}`,
    );
    expect(search.ok()).toBeTruthy();
    expect(await search.text()).not.toContain(marker);
  }
});
