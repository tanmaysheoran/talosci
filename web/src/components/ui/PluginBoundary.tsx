import React from "react";

interface PluginBoundaryProps {
  name: string;
  children: React.ReactNode;
}

export class PluginBoundary extends React.Component<PluginBoundaryProps, { message: string | null }> {
  state = { message: null as string | null };

  static getDerivedStateFromError(error: unknown) {
    return { message: error instanceof Error ? error.message : String(error) };
  }

  render() {
    if (this.state.message === null) return this.props.children;
    return (
      <div className="workspace-error" role="alert">
        The {this.props.name} view stopped working. {this.state.message}
      </div>
    );
  }
}
