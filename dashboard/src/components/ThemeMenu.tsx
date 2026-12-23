import {
  Button,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
  Stack,
  useTheme,
} from "@alexgorbatchev/shadcn";
import type { ThemeMode } from "@alexgorbatchev/shadcn";
import { Moon, Sun, SunMoon } from "lucide-react";

const modes = [
  { value: "system", label: "System", icon: SunMoon },
  { value: "light", label: "Light", icon: Sun },
  { value: "dark", label: "Dark", icon: Moon },
] as const;

interface IThemeMenuProps {
  iconOnly?: boolean;
}
export function ThemeMenu({ iconOnly = false }: IThemeMenuProps) {
  const { theme, setTheme } = useTheme();
  const Icon = modes.find((mode) => mode.value === theme)?.icon ?? SunMoon;
  return (
    <Stack data-testid="ThemeMenu">
      <DropdownMenu>
        <DropdownMenuTrigger
          aria-label="Theme"
          title="Theme"
          render={<Button variant="ghost" size={iconOnly ? "icon" : "default"} />}
        >
          <Icon size={16} aria-hidden />
          {!iconOnly && "Theme"}
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuRadioGroup value={theme} onValueChange={(value: ThemeMode) => setTheme(value)}>
            {modes.map(({ value, label, icon: ModeIcon }) => (
              <DropdownMenuRadioItem key={value} value={value} closeOnClick>
                <ModeIcon size={16} aria-hidden />
                {label}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
        </DropdownMenuContent>
      </DropdownMenu>
    </Stack>
  );
}
