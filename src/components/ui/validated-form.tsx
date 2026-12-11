// Added for Dok. Licensed under Apache-2.0.
import { type ComponentProps, useEffect, useId, useState } from "react";
import { Alert } from "./alert";

type Control = HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement;

function isControl(element: Element): element is Control {
  return (
    element instanceof HTMLInputElement ||
    element instanceof HTMLSelectElement ||
    element instanceof HTMLTextAreaElement
  );
}

function messageFor(control: Control): string {
  const { validity } = control;
  const label =
    control.getAttribute("aria-label") ||
    control.labels?.[0]?.textContent?.trim();
  const field = label || "This field";
  if (validity.valueMissing) return `${field} is required.`;
  if (control instanceof HTMLInputElement && control.type === "number") {
    if (validity.rangeUnderflow || validity.rangeOverflow) {
      if (control.min && control.max)
        return `${field} must be between ${control.min} and ${control.max}.`;
      if (control.min) return `${field} must be at least ${control.min}.`;
      if (control.max) return `${field} must be at most ${control.max}.`;
    }
    if (validity.badInput) return `${field} must be a number.`;
    if (validity.stepMismatch) return `${field} must match the allowed increment.`;
  }
  if (control instanceof HTMLInputElement || control instanceof HTMLTextAreaElement) {
    if (validity.tooShort)
      return `${field} must have at least ${control.minLength} characters.`;
    if (validity.tooLong)
      return `${field} must have at most ${control.maxLength} characters.`;
  }
  if (validity.typeMismatch && control instanceof HTMLInputElement) {
    if (control.type === "email") return "Enter a valid email address.";
    if (control.type === "url") return "Enter a valid URL.";
  }
  return `${field} has an invalid value.`;
}

export function ValidatedForm({
  children,
  onChange,
  onSubmit,
  ...props
}: ComponentProps<"form">) {
  const id = useId();
  const [issue, setIssue] = useState<{
    control: Control;
    message: string;
  } | null>(null);
  const control = issue?.control;

  useEffect(() => {
    if (!control) return;
    const wasInvalid = control.getAttribute("aria-invalid");
    const description = control.getAttribute("aria-describedby");
    control.setAttribute("aria-invalid", "true");
    control.setAttribute(
      "aria-describedby",
      description ? `${description} ${id}` : id,
    );
    return () => {
      if (wasInvalid === null) control.removeAttribute("aria-invalid");
      else control.setAttribute("aria-invalid", wasInvalid);
      if (description === null) control.removeAttribute("aria-describedby");
      else control.setAttribute("aria-describedby", description);
    };
  }, [control, id]);

  return (
    <>
      <form
        {...props}
        noValidate
        onChange={(event) => {
          setIssue(null);
          onChange?.(event);
        }}
        onSubmit={(event) => {
          const invalid = Array.from(event.currentTarget.elements).find(
            (element): element is Control =>
              isControl(element) && element.willValidate && !element.validity.valid,
          );
          if (invalid) {
            event.preventDefault();
            setIssue({ control: invalid, message: messageFor(invalid) });
            invalid.focus();
            return;
          }
          setIssue(null);
          onSubmit?.(event);
        }}
      >
        {children}
      </form>
      {issue && (
        <Alert
          id={id}
          variant="destructive"
          className="rounded-lg border-destructive/30 bg-destructive/10 px-3 py-2 text-xs"
        >
          {issue.message}
        </Alert>
      )}
    </>
  );
}
