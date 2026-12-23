import type { SVGProps } from "react";

// Slop Factory's mark. Keeps the upstream component name so upstream updates merge cleanly.
export function T3Wordmark(props: SVGProps<SVGSVGElement>) {
  return (
    <svg {...props} viewBox="2 2 20 20" xmlns="http://www.w3.org/2000/svg">
      <path
        d="M2 22V11l5 3.5V11l5 3.5V11l3 2.1V2h4v11.5c0 1 1.2 1 1.2 0V11c0-1.1 1.8-1.1 1.8 0v11z"
        fill="currentColor"
      />
    </svg>
  );
}
