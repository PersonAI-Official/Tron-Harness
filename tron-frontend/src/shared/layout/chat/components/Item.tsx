import React from "react";
import { cn } from "@/shared/lib/utils";

interface ItemProps extends React.HTMLAttributes<HTMLDivElement> {
  left?: React.ReactNode;
  right?: React.ReactNode;
  className?: string;
  disableDefaultHover?: boolean;
}

const Item = ({ left, right, className, disableDefaultHover, onClick, ...rest }: ItemProps) => {
  return (
    <div
      className={cn(
        "px-2 h-8 flex text-base rounded justify-between items-center",
        !disableDefaultHover && "hover:bg-sidebar-accent hover:text-sidebar-accent-foreground",
        className,
      )}
      onClick={onClick}
      {...rest}
    >
      {left ? left : null}
      {right ? right : null}
    </div>
  );
};

export default Item;
