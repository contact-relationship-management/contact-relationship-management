// CRM-T345: the built server, as the container runs it, passes an attachment of the service's default
// largest size through the proxy. `vite preview` (which the other tests use) has no body limit, so
// this starts `build/` itself, with the limit the Containerfile sets.
import { expect, test } from "@playwright/test";
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";

const DEFAULT_ATTACHMENT_MAX_BYTES = 10 * 1024 * 1024;

test("the built server passes a 10 MiB upload to the service, and refuses one byte more", async () => {
  const limit = /\bBODY_SIZE_LIMIT=(\S+)/.exec(
    readFileSync("Containerfile", "utf8"),
  )?.[1];
  expect(limit, "the Containerfile sets BODY_SIZE_LIMIT").toBeTruthy();

  const received: number[] = [];
  const service = createServer((request, response) => {
    let bytes = 0;
    request.on("data", (chunk: Buffer) => (bytes += chunk.length));
    request.on("end", () => {
      received.push(bytes);
      response.writeHead(201, { "content-type": "application/json" });
      response.end("{}");
    });
  });
  await new Promise<void>((done) => service.listen(0, "127.0.0.1", done));
  const spare = createServer();
  await new Promise<void>((done) => spare.listen(0, "127.0.0.1", done));
  const { port } = spare.address() as AddressInfo;
  spare.close();

  const ui = spawn(process.execPath, ["build"], {
    env: {
      ...process.env,
      HOST: "127.0.0.1",
      PORT: String(port),
      BODY_SIZE_LIMIT: limit,
      CONTACT_RELATIONSHIP_MANAGEMENT_API_URL: `http://127.0.0.1:${(service.address() as AddressInfo).port}/api`,
    },
    stdio: "ignore",
  });
  const upload = (size: number) =>
    fetch(
      `http://127.0.0.1:${port}/api/proxy/contacts/c1/attachments?name=a.txt`,
      {
        method: "POST",
        headers: {
          "content-type": "application/octet-stream",
          "sec-fetch-site": "same-origin",
        },
        body: new Uint8Array(size),
      },
    );
  try {
    await expect
      .poll(() =>
        fetch(`http://127.0.0.1:${port}/accessibility`).then(
          (r) => r.status,
          () => 0,
        ),
      )
      .toBe(200);
    expect((await upload(DEFAULT_ATTACHMENT_MAX_BYTES)).status).toBe(201);
    expect(received).toEqual([DEFAULT_ATTACHMENT_MAX_BYTES]);
    expect((await upload(DEFAULT_ATTACHMENT_MAX_BYTES + 1)).ok).toBe(false);
    expect(received).toHaveLength(1);
  } finally {
    ui.kill();
    service.close();
  }
});
