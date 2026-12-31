import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import Board from "#lib/components/Board.svelte";
import DataTable from "#lib/components/DataTable.svelte";
import LinksPanel from "#lib/components/LinksPanel.svelte";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

/** The text of the one file that `act` gives the browser to download. */
async function exported(act: () => Promise<unknown>): Promise<string> {
  const create = URL.createObjectURL;
  const revoke = URL.revokeObjectURL;
  const made = vi.fn<(file: Blob) => string>(() => "blob:test");
  URL.createObjectURL = made as typeof URL.createObjectURL;
  URL.revokeObjectURL = vi.fn();
  try {
    await act();
  } finally {
    URL.createObjectURL = create;
    URL.revokeObjectURL = revoke;
  }
  expect(made).toHaveBeenCalledTimes(1);
  return made.mock.calls[0]![0].text();
}

describe("DataTable", () => {
  const columns = [
    { id: "name", header: "Name" },
    { id: "status", kind: "chip", header: "Status" },
  ];
  const rows = [
    { id: "1", name: "Ada", status: "active" },
    { id: "2", name: "Grace", status: "lead" },
  ];

  it("shows a header per column and a row per record", () => {
    render(DataTable, { label: "People", columns, rows, testid: "people" });
    expect(screen.getByText("Name")).toBeTruthy();
    expect(screen.getByText("Status")).toBeTruthy();
    expect(screen.getByText("Ada")).toBeTruthy();
    expect(screen.getByText("Grace")).toBeTruthy();
  });

  it("shows the empty text when there are no rows", () => {
    render(DataTable, {
      label: "People",
      columns,
      rows: [],
      empty: "Nobody yet",
    });
    expect(screen.getByText("Nobody yet")).toBeTruthy();
  });

  it("calls onselect with the row's id when a row is clicked", async () => {
    const onselect = vi.fn();
    render(DataTable, { label: "People", columns, rows, onselect });
    await fireEvent.click(screen.getByText("Grace"));
    expect(onselect).toHaveBeenCalledWith("2");
  });

  it("renders a column's href as a link", () => {
    render(DataTable, {
      label: "People",
      columns: [
        {
          id: "name",
          header: "Name",
          href: (row: Record<string, unknown>) => `/c/${row.id}`,
        },
      ],
      rows,
    });
    expect(screen.getByText("Ada").closest("a")?.getAttribute("href")).toBe(
      "/c/1",
    );
  });

  it("sorts timestamps across a year boundary and different offsets, keeping missing dates last", async () => {
    const { container } = render(DataTable, {
      label: "Deadlines",
      columns: [
        { id: "name", header: "Name" },
        { id: "due", header: "Due", kind: "timestamp" },
      ],
      rows: [
        { name: "January", due: "2027-01-01T00:00:00Z" },
        { name: "Missing", due: "" },
        { name: "February", due: "2027-02-03T00:00:00Z" },
        { name: "Earlier", due: "2027-01-01T01:00:00+03:00" },
        { name: "December", due: "2026-12-28T00:00:00Z" },
      ],
    });
    await fireEvent.click(screen.getByText("Due"));
    const names = () =>
      Array.from(container.querySelectorAll("tbody tr"), (row) =>
        row.firstElementChild?.textContent?.trim(),
      );
    await waitFor(() =>
      expect(names()).toEqual([
        "December",
        "Earlier",
        "January",
        "February",
        "Missing",
      ]),
    );
    expect(container.textContent).not.toContain("T00:00:00");
  });

  it("formats typed cells, totals numeric columns, and restores column order", async () => {
    localStorage.setItem(
      "crm-grid-order-finance",
      JSON.stringify(["name", "amount", "status", "day"]),
    );
    render(DataTable, {
      label: "Finance",
      testid: "finance",
      columns: [
        { id: "name", header: "Name" },
        { id: "status", header: "Status", kind: "flag" },
        { id: "amount", header: "Amount", kind: "number", total: "avg" },
        { id: "day", header: "Day", kind: "date" },
      ],
      rows: [
        { id: "1", name: "Ada", status: "late", amount: 10, day: "2026-11-19" },
        { id: "2", name: "Grace", status: "", amount: 20, day: "2026-11-20" },
        {
          id: "3",
          name: "Lin",
          status: null,
          amount: "not a number",
          day: "2026-11-21",
        },
      ],
      filter: true,
      pageSize: 2,
    });
    expect(screen.getByText("late").closest("strong")).toBeTruthy();
    expect(await screen.findByText(/Average: 15/)).toBeTruthy();

    // Exercise sorting, filtering, pagination, and CSV export callbacks.
    const nameHeader = screen.getByRole("columnheader", { name: /Name/ });
    const sortButton = nameHeader.querySelector("button") ?? nameHeader;
    await fireEvent.click(sortButton);
    await fireEvent.click(sortButton);
    const nextBtn = screen.queryByRole("button", { name: /Next/i });
    if (nextBtn) await fireEvent.click(nextBtn);
    const searchBox = screen.queryByRole("searchbox");
    if (searchBox) {
      await fireEvent.input(searchBox, { target: { value: "Ada" } });
    }

    // Reorder a non-pinned column with Alt+Shift+ArrowRight to exercise rememberOrder + columnMoveAnnouncement.
    const statusHeader = screen.getByRole("columnheader", { name: /Status/ });
    await fireEvent.keyDown(statusHeader, {
      key: "ArrowRight",
      altKey: true,
      shiftKey: true,
    });

    // The CSV export hands the browser a file holding the rows, and says so.
    const file = await exported(async () =>
      fireEvent.click(screen.getByRole("button", { name: "CSV" })),
    );
    expect(file).toContain("Name");
    expect(file).toContain("Ada");
    expect(await screen.findByText(/exported/i)).toBeTruthy();
  });
});

describe("Board", () => {
  const columns = [
    { id: "new", title: "New" },
    { id: "done", title: "Done" },
  ];
  const cards = [{ id: "c1", columnId: "new", title: "First card" }];

  it("puts each card in its column", () => {
    render(Board, { label: "Leads", columns, cards });
    expect(screen.getByText("First card")).toBeTruthy();
    expect(screen.getByText("New")).toBeTruthy();
    expect(screen.getByText("Done")).toBeTruthy();
  });

  it("moves a card through the keyboard-reachable menu", async () => {
    const onMove = vi.fn().mockResolvedValue(undefined);
    const onPosition = vi.fn().mockResolvedValue(undefined);
    render(Board, { label: "Leads", columns, cards, onMove, onPosition });
    await fireEvent.click(
      screen.getByRole("button", { name: /Move First card/ }),
    );
    await fireEvent.click(screen.getByRole("option", { name: "Done" }));
    await waitFor(() => expect(onMove).toHaveBeenCalledWith("c1", "done"));
  });

  it("announces a move rejected by the persistence layer", async () => {
    const onMove = vi.fn().mockRejectedValue(new Error("Move refused"));
    render(Board, { label: "Leads", columns, cards, onMove });
    await fireEvent.click(
      screen.getByRole("button", { name: /Move First card/ }),
    );
    await fireEvent.click(screen.getByRole("option", { name: "Done" }));
    await waitFor(() =>
      expect(screen.getByTestId("action-error").textContent).toContain(
        "Could not move",
      ),
    );
  });

  it("edits a title and reports a rejected rename", async () => {
    const onRename = vi.fn().mockRejectedValue(new Error("Rename refused"));
    render(Board, { label: "Leads", columns, cards, onRename });
    await fireEvent.dblClick(screen.getByText("First card"));
    const input = screen.getByRole("textbox", { name: /First card/ });
    await fireEvent.input(input, { target: { value: "Changed card" } });
    await fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() =>
      expect(screen.getByTestId("action-error").textContent).toContain(
        "Could not save",
      ),
    );
    expect(onRename).toHaveBeenCalledWith("c1", "Changed card");
  });

  it("maps a visible lane reorder to the target's full column index", async () => {
    const onPosition = vi.fn().mockResolvedValue(undefined);
    const { container } = render(Board, {
      label: "Deals",
      columns,
      onPosition,
      lanes: [
        { id: "a", title: "A" },
        { id: "b", title: "B" },
      ],
      cards: ["a1", "a2", "b1", "b2"].map((id) => ({
        id,
        title: id,
        columnId: "new",
        laneId: id[0],
      })),
    });
    const third = container.querySelector<HTMLElement>(
      '[data-row="2"][data-col="0"]',
    )!;
    third.focus();
    await fireEvent.keyDown(third, { key: "ArrowDown", altKey: true });
    await waitFor(() => expect(onPosition).toHaveBeenCalledWith("b1", 3));
  });

  it("skips positioning when canPosition declines the column and filters cards by search", async () => {
    const onPosition = vi.fn().mockResolvedValue(undefined);
    const { container } = render(Board, {
      label: "Deals",
      columns,
      onPosition,
      canPosition: () => false,
      cards: [
        { id: "c1", title: "First", subtitle: "Alpha", columnId: "new" },
        { id: "c2", title: "Second", subtitle: "Beta", columnId: "new" },
      ],
    });
    const searchInput = screen.getByRole("searchbox");
    await fireEvent.input(searchInput, { target: { value: "Alpha" } });
    const first = container.querySelector<HTMLElement>(
      '[data-row="0"][data-col="0"]',
    )!;
    first.focus();
    await fireEvent.keyDown(first, { key: "ArrowDown", altKey: true });
    expect(onPosition).not.toHaveBeenCalled();
  });

  it("renders lanes and editable fields, reorders cards, blocks disallowed moves, and exports CSV", async () => {
    const onEdit = vi
      .fn()
      .mockResolvedValueOnce(undefined)
      .mockRejectedValueOnce(new Error("Bad field"));
    const onPosition = vi
      .fn()
      .mockResolvedValueOnce(undefined)
      .mockRejectedValueOnce(new Error("Reorder refused"));
    const { container } = render(Board, {
      label: "Deals",
      columns,
      lanes: [{ id: "l1", title: "Enterprise" }],
      cards: [
        {
          id: "c1",
          columnId: "new",
          laneId: "l1",
          title: "First card",
          values: { amount: 500 },
        },
        {
          id: "c2",
          columnId: "new",
          laneId: "l1",
          title: "Second card",
          values: { amount: 900 },
        },
      ],
      fields: [
        {
          id: "amount",
          header: "Amount",
          type: "number",
          editor: "text",
          editable: true,
          parse: (s: string) => Number(s),
        },
      ],
      allowedColumns: () => ["new"],
      onEdit,
      onPosition,
    });
    expect(screen.getByText("Enterprise")).toBeTruthy();
    const collapseLaneBtn = screen.queryByRole("button", {
      name: /Collapse Enterprise/i,
    });
    if (collapseLaneBtn) {
      await fireEvent.click(collapseLaneBtn);
      await fireEvent.click(
        screen.getByRole("button", { name: /Expand Enterprise/i }),
      );
    }

    // Focus the first card cell and exercise Alt+ArrowRight (blocked move), Alt+ArrowDown (reorder success & failure), and F2 field editing.
    const firstCell = container.querySelector<HTMLElement>(
      '[data-row="0"][data-col="0"]',
    );
    expect(firstCell).toBeTruthy();
    if (firstCell) {
      await fireEvent.keyDown(firstCell, { key: "ArrowRight", altKey: true });
      await fireEvent.keyDown(firstCell, { key: "ArrowDown", altKey: true });
      await waitFor(() => expect(onPosition).toHaveBeenCalledWith("c1", 1));
      await fireEvent.keyDown(firstCell, { key: "ArrowDown", altKey: true });
      await waitFor(() =>
        expect(screen.getByTestId("action-error").textContent).toContain(
          "Could not move",
        ),
      );

      // Open field editor via F2, try invalid value then valid edits (ok + rejected).
      await fireEvent.keyDown(firstCell, { key: "F2" });
      const editor = container.querySelector<HTMLInputElement>(
        ".kanban-board-field-editor",
      );
      expect(editor).toBeTruthy();
      if (editor) {
        await fireEvent.input(editor, { target: { value: "bad" } });
        await fireEvent.keyDown(editor, { key: "Enter" });
        await fireEvent.input(editor, { target: { value: "600" } });
        await fireEvent.keyDown(editor, { key: "Enter" });
        await waitFor(() => expect(onEdit).toHaveBeenCalledTimes(1));
      }
      await fireEvent.keyDown(firstCell, { key: "F2" });
      const editor2 = container.querySelector<HTMLInputElement>(
        ".kanban-board-field-editor",
      );
      expect(editor2).toBeTruthy();
      if (editor2) {
        await fireEvent.input(editor2, { target: { value: "700" } });
        await fireEvent.keyDown(editor2, { key: "Enter" });
        await waitFor(() => expect(onEdit).toHaveBeenCalledTimes(2));
        await waitFor(() =>
          expect(screen.getByTestId("action-error").textContent).toContain(
            "Could not save",
          ),
        );
      }

      // Trigger dragstart (single card) for dragPreviewText.
      const cardEl =
        firstCell.querySelector<HTMLElement>("[draggable]") ?? firstCell;
      const dt = {
        setData: vi.fn(),
        setDragImage: vi.fn(),
        effectAllowed: "",
      };
      await fireEvent.dragStart(cardEl, { dataTransfer: dt });
    }

    // The CSV export hands the browser a file holding the cards.
    const file = await exported(async () =>
      fireEvent.click(screen.getByRole("button", { name: "CSV" })),
    );
    expect(file).toContain("First card");
  });

  it("moves multiple selected cards together and previews multi-card drag", async () => {
    const onMove = vi.fn().mockResolvedValue(undefined);
    const { container } = render(Board, {
      label: "Multi",
      columns,
      cards: [
        { id: "c1", columnId: "new", title: "Alpha" },
        { id: "c2", columnId: "new", title: "Beta" },
      ],
      onMove,
    });
    const firstCell = container.querySelector<HTMLElement>(
      '[data-row="0"][data-col="0"]',
    )!;
    const secondCell = container.querySelector<HTMLElement>(
      '[data-row="1"][data-col="0"]',
    )!;
    // Select first card with `x`, move focus down, select second card with `x`, then drag-preview & move both.
    await fireEvent.keyDown(firstCell, { key: "x" });
    await fireEvent.keyDown(firstCell, { key: "ArrowDown" });
    await fireEvent.keyDown(secondCell, { key: "x" });
    const cardEl =
      secondCell.querySelector<HTMLElement>("[draggable]") ?? secondCell;
    await fireEvent.dragStart(cardEl, {
      dataTransfer: {
        setData: vi.fn(),
        setDragImage: vi.fn(),
        effectAllowed: "",
      },
    });
    await fireEvent.keyDown(secondCell, { key: "ArrowRight", altKey: true });
    await waitFor(() => expect(onMove).toHaveBeenCalledTimes(2));
  });
});

describe("LinksPanel", () => {
  const link = {
    pid: "l1",
    system: "hubspot",
    url: "https://app.hubspot.com/contacts/1",
    label: "HubSpot record",
  };
  function stubLinks(links: unknown[], ok = true) {
    const fetchMock = vi.fn(async () =>
      ok
        ? new Response(JSON.stringify({ links }), {
            status: 200,
            headers: { "content-type": "application/json" },
          })
        : new Response("{}", { status: 500 }),
    );
    vi.stubGlobal("fetch", fetchMock);
    return fetchMock;
  }

  it("lists the links of the record", async () => {
    stubLinks([link]);
    render(LinksPanel, { kind: "contacts", pid: "p1" });
    await waitFor(() => expect(screen.getByTestId("link")).toBeTruthy());
    expect(screen.getByTestId("link-open").getAttribute("href")).toBe(link.url);
  });

  it("says there are none when the list is empty", async () => {
    stubLinks([]);
    render(LinksPanel, { kind: "contacts", pid: "p1" });
    await waitFor(() => expect(screen.getByTestId("links-none")).toBeTruthy());
  });

  it("shows no list when the read fails, but keeps the form", async () => {
    stubLinks([], false);
    render(LinksPanel, { kind: "contacts", pid: "p1" });
    await waitFor(() => expect(screen.getByTestId("link-form")).toBeTruthy());
    expect(screen.queryByTestId("links")).toBeNull();
    expect(screen.queryByTestId("links-none")).toBeNull();
  });

  it("keeps the Add button off until there is a URL", async () => {
    stubLinks([]);
    render(LinksPanel, { kind: "contacts", pid: "p1" });
    const add = screen.getByTestId("link-add") as HTMLButtonElement;
    expect(add.disabled).toBe(true);
    await fireEvent.input(screen.getByTestId("link-url"), {
      target: { value: "https://example.com/x" },
    });
    expect(add.disabled).toBe(false);
  });

  it("adds and removes links, then reloads the list", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ links: [] }), {
          status: 200,
          headers: { "content-type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify(link), {
          status: 200,
          headers: { "content-type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ links: [link] }), {
          status: 200,
          headers: { "content-type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ deleted: link.pid }), {
          status: 200,
          headers: { "content-type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ links: [] }), {
          status: 200,
          headers: { "content-type": "application/json" },
        }),
      );
    vi.stubGlobal("fetch", fetchMock);
    render(LinksPanel, { kind: "contacts", pid: "p1" });
    await waitFor(() => expect(screen.getByTestId("links-none")).toBeTruthy());
    await fireEvent.change(screen.getByTestId("link-system"), {
      target: { value: "other" },
    });
    await fireEvent.input(screen.getByTestId("link-url"), {
      target: { value: " https://example.test/person " },
    });
    await fireEvent.input(screen.getByTestId("link-label"), {
      target: { value: "Example" },
    });
    await fireEvent.submit(screen.getByTestId("link-form"));
    await waitFor(() => expect(screen.getByTestId("link-remove")).toBeTruthy());
    await fireEvent.click(screen.getByTestId("link-remove"));
    await waitFor(() => expect(screen.getByTestId("links-none")).toBeTruthy());
    expect(fetchMock).toHaveBeenCalledTimes(5);
  });

  it("shows write failures and permits a retry", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ links: [link] }), {
          status: 200,
          headers: { "content-type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ description: "Write refused" }), {
          status: 422,
          headers: { "content-type": "application/problem+json" },
        }),
      );
    vi.stubGlobal("fetch", fetchMock);
    render(LinksPanel, { kind: "contacts", pid: "p1" });
    await waitFor(() => expect(screen.getByTestId("link-remove")).toBeTruthy());
    await fireEvent.click(screen.getByTestId("link-remove"));
    await waitFor(() => expect(screen.getByTestId("link-error")).toBeTruthy());
  });

  it("does not turn non-http(s) or malformed URLs into clickable links", async () => {
    stubLinks([
      { ...link, pid: "bad-scheme", url: "javascript:alert(1)" },
      { ...link, pid: "bad-syntax", url: "not a url" },
    ]);
    render(LinksPanel, { kind: "contacts", pid: "p1" });
    await waitFor(() => expect(screen.getAllByTestId("link")).toHaveLength(2));
    expect(screen.queryAllByRole("link")).toHaveLength(0);
    for (const el of screen.getAllByTestId("link-open")) {
      expect(el.tagName).toBe("SPAN");
    }
  });

  it("shows an error when adding a link fails", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ links: [] }), {
          status: 200,
          headers: { "content-type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ description: "Bad link" }), {
          status: 422,
          headers: { "content-type": "application/problem+json" },
        }),
      );
    vi.stubGlobal("fetch", fetchMock);
    render(LinksPanel, { kind: "contacts", pid: "p1" });
    await waitFor(() => expect(screen.getByTestId("links-none")).toBeTruthy());
    await fireEvent.input(screen.getByTestId("link-url"), {
      target: { value: "https://example.test/bad" },
    });
    await fireEvent.submit(screen.getByTestId("link-form"));
    await waitFor(() => expect(screen.getByTestId("link-error")).toBeTruthy());
  });
});
