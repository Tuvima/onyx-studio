import { NavLink } from "react-router";

const links = [
  { to: "/chat", label: "Chat" },
  { to: "/models", label: "Models" },
  { to: "/dashboard", label: "Dashboard" },
  { to: "/settings", label: "Settings" },
];

/**
 * Main navigation. A sidebar from 768 px wide; a top bar below that.
 */
export function Sidebar() {
  return (
    <nav
      aria-label="Main"
      className="flex shrink-0 flex-col gap-3 border-b border-stone-850 bg-stone-900 p-3 md:h-full md:w-60 md:border-r md:border-b-0 md:p-4"
    >
      <img
        src="/brand/onyx-studio-wordmark-on-dark.svg"
        alt="Onyx Studio"
        className="h-6 w-auto self-start md:mx-2"
      />
      <ul className="flex flex-row gap-1 md:flex-col md:gap-0.5">
        {links.map((link) => (
          <li key={link.to} className="flex-1 md:flex-none">
            <NavLink
              to={link.to}
              className={({ isActive }) =>
                [
                  "flex min-h-10 items-center justify-center rounded-lg px-3 md:justify-start",
                  isActive
                    ? "bg-stone-850 font-semibold text-stone-50"
                    : "text-stone-200 hover:bg-stone-850/60",
                ].join(" ")
              }
            >
              {({ isActive }) => (
                <>
                  <span
                    aria-hidden="true"
                    className={`mr-2.5 hidden h-2 w-2 rounded-full md:inline-block ${
                      isActive ? "bg-ember-500" : "bg-transparent"
                    }`}
                  />
                  {link.label}
                </>
              )}
            </NavLink>
          </li>
        ))}
      </ul>
    </nav>
  );
}
