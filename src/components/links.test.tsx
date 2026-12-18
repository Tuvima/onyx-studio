import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { SafeMarkdown, safeImageSrc, safeLinkHref } from "./SafeMarkdown";
import { decideLink, isHuggingFaceHost, parseExternalUrl } from "./links";

describe("link rules", () => {
  it("only secure addresses with a real host may leave the app", () => {
    expect(parseExternalUrl("https://huggingface.co/a/b")?.hostname).toBe("huggingface.co");
    for (const bad of ["http://huggingface.co", "javascript:alert(1)", "file:///etc/passwd", "https://localhost/x", "https://user:pw@evil.com/", "https://a.com/ b", "", "not a url"]) {
      expect(parseExternalUrl(bad), bad).toBeNull();
    }
  });
  it("asks unless the site was trusted, per site", () => {
    expect(decideLink("https://huggingface.co/x", [])).toEqual({ action: "ask", url: "https://huggingface.co/x", host: "huggingface.co" });
    expect(decideLink("https://huggingface.co/x", ["huggingface.co"]).action).toBe("open");
    expect(decideLink("https://github.com/x", ["huggingface.co"]).action).toBe("ask");
    expect(decideLink("ftp://x.com", []).action).toBe("refuse");
  });
  it("knows Hugging Face's hosts", () => {
    expect(isHuggingFaceHost("huggingface.co")).toBe(true);
    expect(isHuggingFaceHost("cdn-lfs.huggingface.co")).toBe(true);
    expect(isHuggingFaceHost("evilhuggingface.co")).toBe(false);
    expect(isHuggingFaceHost("huggingface.co.evil.com")).toBe(false);
  });
});

describe("markdown sanitiser", () => {
  const base = "https://huggingface.co/o/r/resolve/main/";
  it("keeps links and images only when safe", () => {
    expect(safeLinkHref("https://example.com/a", base)).toBe("https://example.com/a");
    expect(safeLinkHref("javascript:alert(1)", base)).toBeNull();
    expect(safeLinkHref("data:text/html,x", base)).toBeNull();
    expect(safeLinkHref("chart.md", base)).toBe("https://huggingface.co/o/r/resolve/main/chart.md");
    expect(safeImageSrc("chart.png", base)).toBe("https://huggingface.co/o/r/resolve/main/chart.png");
    expect(safeImageSrc("https://cdn-lfs.huggingface.co/x.png", base)).toBe("https://cdn-lfs.huggingface.co/x.png");
    expect(safeImageSrc("https://evil.example/x.png", base)).toBeNull();
    expect(safeImageSrc("http://huggingface.co/x.png", base)).toBeNull();
    expect(safeImageSrc("data:image/png;base64,AAAA", base)).toBeNull();
  });
  it("strips scripts, raw HTML and foreign images but keeps the text", () => {
    const { container } = render(
      <SafeMarkdown
        onLink={() => {}}
        text={'# Title\n\n<script>alert(1)</script>\n<img src="https://evil.example/t.gif" onerror="alert(1)">\n<iframe src="https://evil.example"></iframe>\n\n![alt text](https://evil.example/x.png)\n\n[bad](javascript:alert(1))\n\n**bold**'}
      />,
    );
    expect(container.querySelector("script, iframe, style, object, embed")).toBeNull();
    expect(container.querySelector("img")).toBeNull();
    expect(container.innerHTML).not.toContain("onerror");
    expect(container.innerHTML).not.toContain("evil.example");
    expect(container.querySelector("a")).toBeNull();
    expect(screen.getByText("alt text")).toBeTruthy();
    expect(screen.getByText("bad")).toBeTruthy();
    expect(container.querySelector("strong")?.textContent).toBe("bold");
  });
  it("never navigates by itself: a click goes to onLink", () => {
    let got = "";
    render(<SafeMarkdown onLink={(u) => (got = u)} text="[go](https://example.com/p)" />);
    const ev = new MouseEvent("click", { bubbles: true, cancelable: true });
    screen.getByRole("link", { name: "go" }).dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    expect(got).toBe("https://example.com/p");
  });
});
