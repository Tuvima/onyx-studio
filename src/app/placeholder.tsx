/** Placeholder page used until each screen area is built. */
export function PlaceholderPage({ title }: { title: string }) {
  return (
    <section className="flex flex-col gap-2 p-5 md:p-7">
      <h1 className="text-[28px] font-semibold leading-tight text-stone-50">{title}</h1>
      <p className="text-text-secondary">This screen is coming soon.</p>
    </section>
  );
}
