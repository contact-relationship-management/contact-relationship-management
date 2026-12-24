# Frequently asked questions

## Getting started

### How can I try the CRM without a database or an email account?

With Node.js 26 and pnpm installed, run these commands from the repository root.

```sh
cd contact-relationship-management-ui-with-svelte
pnpm install
CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=on pnpm dev
```

Open the address the server prints, go to `/tour`, and choose **Start the tour**. Each sign-in gets its own set of fictional contacts, deals, campaigns and tickets in memory. You can try a campaign without emailing anyone. If the start button is missing, restart the UI with the setting above. [Installation guide](../../INSTALL.md#svelte-front-end)

### Can my team put real customer data into this?

Use synthetic data only. The project is a demonstration. Its production checklist still calls for independent security and accessibility assessments, and the email provider review is open. The checklist explains what evidence a team would need before using real records. [Path to production](../../locales/en-us/path-to-production/index.md) · [First-release checklist](../../spec/compliance/first-release-checklist.md)

### Do I need the project portfolio or workforce software to run the CRM?

No. From the repository root, `podman compose up --build` starts the demo API, PostgreSQL and Redis. Start the web UI separately. The optional integrations let a won deal become a project idea or let workforce events pause marketing to employees. You can try the CRM with both integrations off. [Installation guide](../../INSTALL.md) · [Family bridges tutorial](../tutorial-family-bridges.md)

### How do I make my first calls to the API?

Start the demo with `podman compose up --build` from the repository root, then follow the tutorial. It uses `curl` to record a contact, record and withdraw consent, run a simulated campaign and check the audit trail. The demo has sign-in turned off, so use fictional data. [First calls to the API](../tutorial-first-api-calls.md)

## Contacts and imports

### Should I create a contact, an account, a lead or a deal?

A **contact** is your relationship with a person. An **account** is your relationship with an organization. Use a **lead** to track an enquiry while you qualify it, and a **deal** to track a sale through a pipeline. For example, two buyers at one company can have separate contact histories, belong to the same account and return for a later sale. [Scope and record ownership](../../spec/scope.md) · [Sales automation](../../spec/sales-automation.md)

### Can I bring in my spreadsheet and check it before saving?

Yes. Open the import page under **Contacts**, **Accounts** or **Leads** and supply a CSV file. For contacts, map the display name and email columns. For accounts, map the organization name. Preview the mapping to see which rows are valid, why a row failed and which records may be duplicates. For a contact or account import, record where the list came from and when you obtained it. Newly imported contacts start without marketing consent. [Contact and account imports](../../spec/requirements.md#crm-r43--bring-in-contacts-and-accounts-from-a-spreadsheet) · [Lead imports](../../spec/requirements.md#crm-r34--bring-in-a-list-of-leads-from-a-spreadsheet-and-take-it-back-out)

### Why does a contact have a person reference, and where do I correct their email?

Correct the address in the person service. The CRM uses a reference such as `person:<uuid>` to associate that person with their activities, deals, tickets and consent history. When a live email integration needs an address, it looks it up in the person service at send time. [Record ownership](../../spec/scope.md#boundary-with-the-family) · [Email delivery](../../INSTALL.md#sending-email)

### Two records look like the same person. How do I combine them?

Open the contact you want to keep and review its suggested duplicates. Preview a merge to see what would move, including activities and tickets. An administrator can confirm the merge with a reason. The surviving contact keeps the stricter consent for each purpose. Merging CRM contacts leaves the underlying person records separate. If you chose the wrong contact, an administrator can preview an undo from the merge history while the necessary records are still retained. [Contact merging](../../spec/requirements.md#crm-r24--merge-two-contacts-into-one) · [Undoing a merge](../../spec/requirements.md#crm-r26--undo-a-merge)

## Sales and follow-up

### Why is this lead marked hot, and does that open a deal?

On **Leads**, select the lead and choose **Score breakdown** to see the points each rule contributed. A referral or recent activity can add points, and an unsubscribe can subtract them. A score of 70 or more earns the hot label. Conversion is a separate decision. Converting a qualified lead links or creates its contact and can open a deal at the same time. [Lead scoring and conversion](../../spec/sales-automation.md#lead-management--scoring)

### How do I make sure someone follows up after a call?

Record the call on the relationship, then create a task with an assignee and a reminder time. When the reminder is due, the CRM puts it in the assignee’s notifications inbox if the task is still open and they can access the record. A call log on its own schedules no reminder. [Tasks and reminders](../../spec/requirements.md#crm-r32--tasks-with-reminders-and-an-inbox-that-tells-me-when-they-are-due)

### Why is my sales forecast smaller than my pipeline, and can I see it in one currency?

The pipeline shows the face value of open deals. The forecast weights each deal by its stage probability. For example, a EUR 10,000 deal at 40% contributes EUR 4,000. The forecast shows separate totals by currency. Choose **Show in** on the deal board to see a converted total. Check the rates and the amounts left out if a rate is missing. [Forecast calculation](../../spec/sales-automation.md#forecasting) · [Currency conversion](../../spec/requirements.md#crm-r53--converted-forecast)

## Campaigns and consent

### I ran a campaign. Why did no email arrive?

The guided tour and the default API simulate delivery, so a completed campaign can produce figures without putting mail in an inbox. To test delivery with synthetic contacts, use the local test mail server described in the installation guide. With a real sender configured, a campaign can also be queued while a worker processes it. [Sending email](../../INSTALL.md#sending-email) · [Local test mailbox](../../INSTALL.md#local-mail-server)

### Why was one contact skipped when others received the campaign?

Check the segment filters and the contact’s consent for the campaign’s purpose. A newsletter grant, for example, does not authorize an events campaign. Pending confirmation or a withdrawal blocks that purpose at send time. If your team uses the workforce integration, an active employment also pauses marketing. Ending the last employment lifts that pause, and the contact’s recorded consent still governs the send. [Consent by purpose](../../spec/requirements.md#crm-r29--consent-per-purpose-and-double-opt-in) · [Employment and marketing](../tutorial-family-bridges.md)

### Can someone stop newsletters but keep product updates?

Yes. Unsubscribing from a newsletter message withdraws consent for that message’s purpose. A contact can also use their signed preferences link to manage newsletters, events, product updates and general marketing individually. Each change records its source and date. [Consent and preferences](../../spec/requirements.md#crm-r29--consent-per-purpose-and-double-opt-in)

## Support and privacy

### Does the support deadline keep running overnight or while I wait for the customer?

Check the ticket’s service-level policy. A policy with a working calendar counts working time. A policy without one counts elapsed time, including overnight. Moving a ticket to **Pending** pauses the clock while you wait for the customer. A ticket that was already late when you paused it still shows that breach. [Working calendars](../../spec/requirements.md#crm-r45--sla-clocks-that-follow-working-hours) · [Pending tickets](../../spec/requirements.md#crm-r55--sla-clocks-that-stop-while-a-ticket-waits-for-the-customer)

### Why can I see a deal but not its amount?

Your access policy can allow you to read a record while hiding sensitive fields such as deal amounts and forecast totals. Treat a hidden amount as unknown. If you need it for your work, ask your administrator to check your access to that record. [Access rules and sensitive fields](../../spec/auth.md)

### A contact wants a copy of their data or asks us to erase it. Where do we start?

A user with full read access to the contact can request an audited JSON export at `GET /api/contacts/{pid}/subject-access`. It includes consent history and linked activities and identifies exclusions. Ask the person service separately for identity data it holds. For erasure, an administrator can use `POST /api/contacts/{pid}/erase`. An open deal, open support ticket or active nurture enrolment can block erasure. Unsubscribing alone leaves the relationship history in place. [Subject access, erasure and retention](../../spec/requirements.md#crm-r20--subject-rights--retention-the-code-side-of-crm-g2)

### Is there a record of who looked at a contact?

Yes. Opening a contact, lead, ticket or account writes an entry to the audit trail with the reader and the time. Lists, searches, reports, dashboards and file downloads write one entry for each request, with a count and without the rows. An administrator can read one record's trail at `GET /api/audits/{pid}` and check that the trail is intact at `GET /api/audits/verify`. A person's own notifications are an exception and are not recorded. The trail does not yet record the reader's network address. [Read audit](../../spec/requirements.md#crm-r104--every-read-and-export-of-sensitive-data-is-audited-and-can-go-to-the-customers-siem)

### A campaign stopped part-way and did not resume. Where do I look?

An administrator can open **Waiting jobs** in the web UI. A send whose background worker was lost is set aside for a person and is listed there with the campaign, the reason and the time. Select it and choose **Run again** to send to the contacts not yet reached, or **Clear** if the campaign has already been run again. A contact whose delivery was in progress when the worker was lost receives the message a second time only if the campaign is set to send again. [Operations runbook](../../spec/compliance/operations-runbook.md#5-logging-and-monitoring)

## Language and mobile use

### Can colleagues use different languages and number formats?

Yes. Each person can choose a language in the web UI. Arabic reads right to left, and the page locale determines how to enter amounts. For example, enter `12,50` for twelve euros and fifty cents on the German deal form. English is the source text. The other interface translations are machine-written drafts awaiting speaker review. [Locale and number formats](../../spec/worldwide.md) · [Translation review status](../../contact-relationship-management-ui-with-svelte/spec/translation-register.md)

### Can I log a visit from my phone if I have no signal?

Wait until you have a connection to log the visit. The iOS and Android apps can show a contact’s history, deals and tickets and record a call, email, meeting, note or task. They keep records and sign-in tokens in memory and have no offline queue. Use the web UI to change consent. The native apps currently ship in English and are available to build from source. [Mobile features and limits](../../spec/mobile-apps/index.md)

## How the questions were chosen

These are anticipated questions, drawn from this CRM’s workflows and from tasks covered in other projects’ public help guides. The links below show which topics informed the selection.

- Bringing records across from an existing system. [Zoho CRM administrator quick start](https://help.zoho.com/portal/en/kb/crm/getting-started/articles/admin-quick-start)
- Following up and deciding when a lead becomes a deal. [Frappe CRM first steps](https://docs.frappe.io/crm/setup-guide/your-first-steps-with-frappe-crm)
- Understanding how a deal’s probability affects forecast revenue. [Odoo CRM forecast guide](https://www.odoo.com/documentation/19.0/applications/sales/crm/performance/forecast_report.html)
- Reviewing duplicate records and managing mailing subscriptions. [CiviCRM Deduper guide](https://docs.civicrm.org/deduper/en/latest/) · [CiviMail setup](https://docs.civicrm.org/user/en/latest/email/set-up/)
- Tracking follow-up activity by sales stage. [RD Station sales activity guide, in Portuguese](https://ajuda.rdstation.com/s/article/Relat%C3%B3rio-de-Atividades-de-vendas?language=pt_BR)
