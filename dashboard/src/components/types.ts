import type { SessionClient } from "../client";
import type { ISession, IState, Listener } from "../types";
export interface IClientProps {
  client: SessionClient;
}
export interface IPageProps extends IClientProps {
  state: IState;
}
export interface IEditorProps extends IClientProps {
  session?: ISession;
  onClose: Listener;
}
export interface ISessionCardProps extends IClientProps {
  session: ISession;
  role: string;
  canPreview: boolean;
}
export interface IActivityProps extends IClientProps {
  id?: string;
  label?: string;
}
