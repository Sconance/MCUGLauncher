import { pickFolder } from "../../api/commands/pathPicker";
import { useToast } from "../../shell/toast";

interface GameDirectoryListProps {
  roots: readonly string[];
  activeRoot: string;
  pending: boolean;
  onOpen: (path: string) => void;
}

export default function GameDirectoryList({ roots, activeRoot, pending, onOpen }: GameDirectoryListProps) {
  const { notify } = useToast();

  const addDirectory = async () => {
    try {
      const path = await pickFolder({ title: "选择游戏目录" });
      if (path) onOpen(path);
    } catch (error) {
      notify(error instanceof Error ? error.message : "无法打开目录选择器。");
    }
  };

  return (
    <div className="im-all">
      <div className="im-directory-header">
        <h1 className="page-title">游戏目录</h1>
        <button type="button" className="btn primary" disabled={pending} onClick={() => void addDirectory()}>
          添加游戏目录
        </button>
      </div>
      {roots.length === 0 ? <p className="muted">尚未添加游戏目录。</p> : null}
      <div className="im-all-list">
        {roots.map((path) => (
          <div key={path} className={`im-all-item${path === activeRoot ? " is-current" : ""}`}>
            <button
              type="button"
              className="im-all-main"
              disabled={pending}
              aria-current={path === activeRoot}
              onClick={() => onOpen(path)}
            >
              <span className="im-all-text">
                <span className="im-directory-path">{path}</span>
                {path === activeRoot ? <span className="im-all-sub">当前游戏目录</span> : null}
              </span>
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
