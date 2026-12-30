# Obligations by deployment (supplier pack template)

*Drafted 2026-12-30 (CRM-T339, CRM-T340).* Template for the hosting supplier and deploying
organisation to record legal, governance, operational, and pilot-readiness obligations before
go-live. This is an engineering and procurement template, **not legal advice** and **not a signed
agreement**.

## 1. Regional and sector obligations to record before go-live

Fill in the rows that apply to the deployment's jurisdiction and data classification, deleting rows
that do not apply and adding local statutory requirements from [regulatory.md](../../regulatory.md).

| Jurisdiction / regime | Mandatory controller & supplier decisions | Evidence to attach to this pack | Status |
| --- | --- | --- | --- |
| **UK GDPR / UK health data** | Controller names an **Article 6** lawful basis and, where special-category data is processed, an **Article 9** condition (plus Schedule 1 condition under the DPA 2018 where required). Confirm national data opt-out applicability if health/care data is in scope. | Signed DPIA ([dpia.md](../dpia.md)), Record of Processing ([record-of-processing.md](../record-of-processing.md)), UK GDPR Art. 28 processor agreement, Caldicott Guardian / DPO sign-off. | *TBD (Controller)* |
| **US HIPAA (if PHI is in scope)** | Establish **Covered Entity** and **Business Associate** roles. Execute written Business Associate Agreements (BAAs) between the Covered Entity and hosting supplier, and flow-down BAAs with every subcontractor/sub-processor handling PHI (cloud host, managed DB, backups, mail relay, log storage). | Executed BAA and subcontractor BAA register ([sub-processors.md](sub-processors.md)); HIPAA Security Rule risk analysis. | *TBD (Covered Entity & BA)* |
| **Australia (ADHA clinical governance model)** | Where health or community-care services deploy the system, adopt a clinical governance model (such as the Australian Digital Health Agency framework) that formally involves patients/consumers and clinicians in governance, safety reviews, and feedback loops. | Named governance committee, consumer/clinician participation record, local safety review cadence. | *TBD (Deployer)* |
| **Other jurisdictions** | Record local consent regime parameters in `consent_profiles` (`CRM-D21`), data residency region (`CONTACT_RELATIONSHIP_MANAGEMENT_DATA_REGION`), and outbound host allow-list (`CONTACT_RELATIONSHIP_MANAGEMENT_OUTBOUND_HOSTS`, `CRM-R106`). | Signed consent-profile acknowledgements, residency configuration output (`GET /api/operations/residency`). | *TBD (Controller)* |

## 2. Deployment governance and contact register

| Field | Value to be completed by supplier and customer |
| --- | --- |
| **Deployment ID (`CONTACT_RELATIONSHIP_MANAGEMENT_DEPLOYMENT_ID`)** | *TBD* |
| **Data Controller (Customer organisation & DPO / Privacy Officer)** | *TBD* |
| **Data Processor (Hosting supplier & Security lead)** | *TBD* |
| **Hosting provider & primary/backup regions** | *TBD* |
| **Sub-processors confirmed (link to completed [sub-processors.md](sub-processors.md))** | *TBD* |
| **Security & breach incident contact (24/7 or contracted hours)** | *TBD* |
| **Contractual breach notification window (hours from discovery)** | *TBD* |
| **Support grant approvers at customer (named individuals)** | *TBD* |
| **Annual independent penetration test date & summary ref (`CRM-R108`)** | *TBD (not yet done)* |
| **Exit retention schedule & erasure certificate counter-signatories (`CRM-R109`)** | *TBD* |

## 3. Patient / live-service pilot readiness — explicit deployer duty (CRM-T340)

Software test coverage, a delivered email, or an empty ticket queue **cannot prove** that the right
person received the promised follow-up. For any live pilot involving patients, service users, or
high-consequence communications, the **deploying organisation** (not the open-source software) owns
and must evidence the following before launch:

1. **Named stop authority:** Designate a named person with unconditional authority to pause or stop
   the pilot immediately if safety, privacy, or accessibility thresholds are breached.
2. **Rehearsed fallback:** Rehearse returning all outstanding work (open tickets, follow-up tasks,
   pending enquiries) to the established service without losing records before admitting live
   participants.
3. **Active pilot safety review:** Agree local staffing and thresholds prior to launch and review
   on a scheduled cadence:
   - wrong-recipient near misses and misdirected messages;
   - missed team or clinical/administrative handovers;
   - overdue or paused work waiting on a reply (`GET /api/insights/leadership-outcomes`,
     `GET /api/insights/sla`);
   - accessibility failures encountered by real users or assistive-technology users (`CRM-T48`).

## 4. Not done / not verified

- All deployment fields above are templates; no customer, legal counsel, privacy officer, or hosting
  supplier has completed or signed them.
- Refer to [shared-responsibility.md](shared-responsibility.md) and
  [intended-use-and-clinical-safety.md](intended-use-and-clinical-safety.md) for the boundary
  between software controls and deployer/supplier duties.
