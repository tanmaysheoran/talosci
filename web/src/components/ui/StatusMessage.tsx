import React from "react";

export const LoadingState: React.FC<{ message?: string }> = ({ message = "Loading…" }) => (
  <div className="status-message status-loading" role="status">
    <span className="status-spinner" aria-hidden="true" />
    <span>{message}</span>
  </div>
);

export const ErrorState: React.FC<{
  title?: string;
  message: string;
  onRetry?: () => void;
}> = ({ title = "Something went wrong", message, onRetry }) => (
  <div className="status-message status-error" role="alert">
    <div>
      <strong>{title}</strong>
      <p>{message}</p>
    </div>
    {onRetry && (
      <button type="button" className="btn btn-sm" onClick={onRetry}>
        Retry
      </button>
    )}
  </div>
);

export const EmptyState: React.FC<{
  title: string;
  description?: string;
  action?: React.ReactNode;
}> = ({ title, description, action }) => (
  <div className="status-message status-empty">
    <h3>{title}</h3>
    {description && <p>{description}</p>}
    {action && <div className="status-action">{action}</div>}
  </div>
);
